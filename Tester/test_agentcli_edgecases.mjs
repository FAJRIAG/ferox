/**
 * Test regresi seluruh edge case hasil audit menyeluruh agentcli:
 *   1. SSRF: domain publik awalan fc/fd (fda.gov, fdroid.org) tidak boleh diblokir; IPv6 fc00::/fd00:: tetap diblokir
 *   2. write_file: membuat parent directory bersarang otomatis
 *   3. edit_file: `$&`, `$$`, `$1`, `$'` tidak dikorupsi; old_string kosong ditolak; read_file pada direktori aman
 *   4. glob dengan awalan `./` tetap cocok; grep file tunggal memakai path relatif
 *   5. LLMClient: HTTP 200 berisi `{error}` dilempar jelas; SSE trailing line tanpa `\n` & sparse `tool_calls` index aman; SSE `evt.error` dilempar
 *   6. runTurn: fallback tool_call id saat provider lokal mengosongkannya
 *   7. parseCliArgs: `--flag=value`, `--help`, `--version`, proteksi flag tanpa nilai
 *   8. os-sandbox: timeout membunuh seluruh process group (`sleep`) tanpa menggantung
 *   9. slash-commands: `/sandbox invalid` memberi peringatan; `/q` memicu exit
 *  10. CLI `--help` & `--version` keluar 0 tanpa butuh API key
 */
import assert from 'node:assert/strict';
import http from 'node:http';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const tmp = mkdtempSync(path.join(tmpdir(), 'agentcli-edge-'));
process.env.AGENTCLI_HOME = tmp;

const { isPrivateHost, validateUrl } = await import('../Proyek/agentcli/src/domain/policy/security.js');
const { executeTool, createAgentSession } = await import('../Proyek/agentcli/src/interfaces/cli/container.js');
const { LLMClient } = await import('../Proyek/agentcli/src/infrastructure/llm/openai-client.js');
const { execDirectAsync } = await import('../Proyek/agentcli/src/infrastructure/tools/os-sandbox.js');
const { parseCliArgs } = await import('../Proyek/agentcli/src/interfaces/cli/args.js');
const { runTurn } = await import('../Proyek/agentcli/src/application/run-turn.js');
const { dispatchSlashCommand } = await import('../Proyek/agentcli/src/application/slash-commands.js');

try {
  // 1. SSRF public fc/fd domains vs IPv6 ULA
  assert.equal(isPrivateHost('fda.gov'), false, 'fda.gov adalah domain publik');
  assert.equal(isPrivateHost('fdroid.org'), false, 'fdroid.org adalah domain publik');
  assert.equal(isPrivateHost('fc2.com'), false, 'fc2.com adalah domain publik');
  assert.equal(validateUrl('https://fdroid.org/packages').hostname, 'fdroid.org');
  assert.equal(isPrivateHost('[fc00::1]'), true, 'IPv6 fc00::1 harus diblokir');
  assert.equal(isPrivateHost('[fd12:3456::1]'), true, 'IPv6 fd12::1 harus diblokir');

  // 2. write_file nested dir + read_file pada dir
  const wRes = await executeTool('write_file', { path: 'a/b/c/test.js', content: 'const price = "100";\n' }, {
    cwd: tmp, confirm: async () => true,
  });
  assert.match(wRes, /^wrote a\/b\/c\/test\.js/);
  const rDir = await executeTool('read_file', { path: 'a/b' }, { cwd: tmp, confirm: async () => true });
  assert.match(rDir, /is a directory/);

  // 3. edit_file dengan karakter khusus $&, $$, $1, $' & old_string kosong
  const eEmpty = await executeTool('edit_file', { path: 'a/b/c/test.js', old_string: '', new_string: 'x' }, {
    cwd: tmp, confirm: async () => true,
  });
  assert.match(eEmpty, /ERROR: old_string must be a non-empty string/);

  await executeTool('edit_file', {
    path: 'a/b/c/test.js',
    old_string: '"100"',
    new_string: '"$$100 $& $1 $\'"',
  }, { cwd: tmp, confirm: async () => true });
  assert.equal(readFileSync(path.join(tmp, 'a/b/c/test.js'), 'utf8'), 'const price = "$$100 $& $1 $\'";\n');

  // 4. glob dengan awalan ./ & grep file tunggal memakai path relatif
  const gRes = await executeTool('glob', { pattern: './a/**/*.js' }, { cwd: tmp, confirm: async () => true });
  assert.equal(gRes, 'a/b/c/test.js');
  const grepRes = await executeTool('grep', { pattern: 'price', path: 'a/b/c/test.js' }, { cwd: tmp, confirm: async () => true });
  assert.ok(grepRes.startsWith('a/b/c/test.js:1:'), `grep single file harus path relatif, dapat: ${grepRes}`);

  // 5. LLMClient error payload, SSE tanpa newline akhir, sparse tool_calls index, SSE error
  let mode = 'err200';
  const server = http.createServer((req, res) => {
    req.resume();
    req.on('end', () => {
      if (mode === 'err200') {
        res.writeHead(200, { 'content-type': 'application/json' });
        res.end(JSON.stringify({ error: { message: 'quota exceeded' } }));
      } else if (mode === 'sse_sparse') {
        res.writeHead(200, { 'content-type': 'text/event-stream' });
        res.write('data: ' + JSON.stringify({ choices: [{ delta: { tool_calls: [{ index: 1, function: { name: 'list_dir', arguments: '{"path":"."}' } }] } }] }) + '\n\n');
        // sengaja tanpa newline penutup di chunk terakhir
        res.end('data: ' + JSON.stringify({ choices: [{ delta: { content: 'tail-ok' } }] }));
      } else if (mode === 'sse_err') {
        res.writeHead(200, { 'content-type': 'text/event-stream' });
        res.end('data: ' + JSON.stringify({ error: { message: 'upstream failed' } }) + '\n\n');
      }
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;

  try {
    const client = new LLMClient({ baseURL: `http://127.0.0.1:${port}/v1`, apiKey: 'k', model: 'm' });
    await assert.rejects(() => client.chat([{ role: 'user', content: 'hi' }]), /quota exceeded/);

    mode = 'sse_sparse';
    const mSparse = await client.chat([{ role: 'user', content: 'hi' }], undefined, { onDelta: () => {} });
    assert.equal(mSparse.content, 'tail-ok', 'baris SSE terakhir tanpa newline harus ikut ter-parse');
    assert.equal(mSparse.tool_calls.length, 1, 'sparse tool_calls tidak boleh menyisakan lubang undefined');
    assert.equal(mSparse.tool_calls[0].function.name, 'list_dir');

    mode = 'sse_err';
    await assert.rejects(() => client.chat([{ role: 'user', content: 'hi' }], undefined, { onDelta: () => {} }), /upstream failed/);
  } finally {
    server.close();
  }

  // 6. runTurn mengisi fallback call.id jika provider lokal mengosongkannya
  let seenToolCallId = null;
  const stubClient = {
    baseURL: 'memory://x',
    model: 'local',
    async chat(msgs) {
      const last = msgs.at(-1);
      if (last.role === 'tool') {
        seenToolCallId = last.tool_call_id;
        return { role: 'assistant', content: 'ok' };
      }
      return {
        role: 'assistant',
        content: null,
        tool_calls: [{ id: '', type: 'function', function: { name: 'list_dir', arguments: '{"path":"."}' } }],
      };
    },
  };
  const session = createAgentSession({ client: stubClient, cwd: tmp });
  await runTurn(session, 'list', { confirm: async () => true, stream: false });
  assert.ok(seenToolCallId && seenToolCallId.startsWith('call_'), `fallback call.id harus terisi, dapat: ${seenToolCallId}`);

  // 7. parseCliArgs: --flag=value, --help, --version, dan guard flag tanpa nilai
  const a1 = parseCliArgs(['--provider=gemini', '--model=gemini-2.5-pro', '--resume=2', '--sandbox'], {});
  assert.equal(a1.providerName, 'gemini');
  assert.equal(a1.model, 'gemini-2.5-pro');
  assert.equal(a1.resume, '2');
  assert.equal(a1.sandbox, true);

  const a2 = parseCliArgs(['--model', '--repl', '-h', '-v'], {});
  assert.equal(a2.model, undefined, '--model tanpa nilai tidak boleh menelan --repl');
  assert.equal(a2.forceRepl, true);
  assert.equal(a2.help, true);
  assert.equal(a2.version, true);

  // 8. os-sandbox process group timeout tidak menggantung pada child subprocess
  const t0 = Date.now();
  const timedOut = await execDirectAsync('sleep 30', { cwd: tmp, timeout: 300 });
  const elapsed = Date.now() - t0;
  assert.match(timedOut, /timed out/);
  assert.ok(elapsed < 3000, `timeout harus selesai cepat, bukan menunggu sleep 30s (${elapsed}ms)`);

  // 9. slash commands edge cases
  const badSb = await dispatchSlashCommand(session, '/sandbox maybe');
  assert.equal(badSb.tone, 'warn');
  const qCmd = await dispatchSlashCommand(session, '/q');
  assert.equal(qCmd.action, 'exit');

  // 10. CLI --help & --version exit 0 tanpa API key
  const bin = path.resolve('Proyek/agentcli/bin/agentcli.js');
  const cleanEnv = { PATH: process.env.PATH, HOME: tmp };
  const hRun = spawnSync('node', [bin, '--help'], { encoding: 'utf8', env: cleanEnv });
  assert.equal(hRun.status, 0);
  assert.match(hRun.stdout, /usage: agentcli/);
  const vRun = spawnSync('node', [bin, '--version'], { encoding: 'utf8', env: cleanEnv });
  assert.equal(vRun.status, 0);
  assert.match(vRun.stdout, /agentcli v/);

  console.log('PASS test_agentcli_edgecases');
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
