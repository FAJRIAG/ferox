/**
 * Test Slice 3: Statistik token/biaya (`/stats`, `/cost`) & pemadatan konteks (`/compact`).
 */
import assert from 'node:assert/strict';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';

const tmp = mkdtempSync(path.join(tmpdir(), 'agentcli-usage-'));
process.env.AGENTCLI_HOME = tmp;

const { UsageTracker, estimateCost } = await import('../Proyek/agentcli/src/domain/conversation/usage.js');
const { compactMessages } = await import('../Proyek/agentcli/src/application/compact-history.js');
const { LLMClient } = await import('../Proyek/agentcli/src/infrastructure/llm/openai-client.js');

function runChild(cmd, args, { input, env }) {
  return new Promise((resolve) => {
    const child = spawn(cmd, args, { env, stdio: ['pipe', 'pipe', 'pipe'] });
    let stdout = '', stderr = '';
    child.stdout.on('data', (c) => { stdout += c; });
    child.stderr.on('data', (c) => { stderr += c; });
    child.on('close', (status) => resolve({ status, stdout, stderr }));
    child.stdin.end(input);
  });
}

// 1. Unit UsageTracker & estimateCost
{
  assert.equal(estimateCost('openai/gpt-4o-mini', 1_000_000, 1_000_000), 0.75);
  assert.equal(estimateCost('deepseek/deepseek-v4-free', 500_000, 500_000), 0);
  assert.equal(estimateCost('unknown-custom-model', 1000, 1000), null);

  const u = new UsageTracker();
  u.record({ promptTokens: 1000, completionTokens: 500, totalTokens: 1500, estimated: false }, 'openai/gpt-4o-mini');
  assert.equal(u.requests, 1);
  assert.equal(u.totalTokens, 1500);
  assert.equal(u.hasCost, true);
  assert.equal(u.hasEstimated, false);
  const summary = u.formatSummary([{ role: 'system', content: 'sys' }], 'openai/gpt-4o-mini');
  assert.match(summary, /total token\s*: 1\.5k \(1500\)/);
  assert.match(summary, /\$/);
}

// 2. Unit compactMessages: pendek tidak dipadatkan; panjang dipadatkan sambil jaga tail + pasangan tool utuh
{
  const shortMsgs = [
    { role: 'system', content: 'sys' },
    { role: 'user', content: 'halo' },
    { role: 'assistant', content: 'hai' },
  ];
  const rShort = await compactMessages({ chat: async () => ({ content: 'x' }) }, shortMsgs);
  assert.equal(rShort.compacted, false);

  const longMsgs = [
    { role: 'system', content: 'sys' },
    { role: 'user', content: 'turn 1: buat modul A ' + 'x'.repeat(400) },
    { role: 'assistant', content: null, tool_calls: [{ id: 'c1', type: 'function', function: { name: 'write_file', arguments: '{}' } }] },
    { role: 'tool', tool_call_id: 'c1', content: 'wrote a.js' },
    { role: 'assistant', content: 'selesai modul A' },
    { role: 'user', content: 'turn 2: perbaiki bug B' },
    { role: 'assistant', content: 'bug B beres' },
    { role: 'user', content: 'turn 3: cek test' },
    { role: 'assistant', content: 'semua hijau' },
    { role: 'user', content: 'turn 4: lanjut deploy' },
    { role: 'assistant', content: 'siap deploy' },
  ];
  let capturedPrompt = '';
  const stub = {
    async chat(promptMsgs) {
      capturedPrompt = promptMsgs[1].content;
      return { role: 'assistant', content: '- Modul A dibuat (a.js)\n- Bug B diperbaiki' };
    },
  };
  const rLong = await compactMessages(stub, longMsgs, { instruction: 'fokus ke file' });
  assert.equal(rLong.compacted, true);
  assert.match(capturedPrompt, /fokus ke file/);
  assert.equal(longMsgs[0].role, 'system');
  assert.match(longMsgs[1].content, /Modul A dibuat/);
  assert.equal(longMsgs[2].role, 'assistant');
  // 2 turn terakhir (turn 3 & turn 4) harus tetap utuh
  assert.equal(longMsgs[3].content, 'turn 3: cek test');
  assert.equal(longMsgs.at(-1).content, 'siap deploy');
  assert.ok(longMsgs.length < rLong.beforeCount);
}

// 3. LLMClient non-stream & SSE usage (dengan dan tanpa usage field dari server)
const server = http.createServer((req, res) => {
  let body = '';
  req.on('data', (c) => { body += c; });
  req.on('end', () => {
    const parsed = JSON.parse(body);
    const lastContent = String(parsed.messages.at(-1)?.content ?? '');
    if (parsed.stream) {
      res.writeHead(200, { 'content-type': 'text/event-stream' });
      res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: 'stream ' } }] }) + '\n\n');
      res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: 'ok' } }] }) + '\n\n');
      if (!lastContent.includes('no-usage')) {
        res.write('data: ' + JSON.stringify({ choices: [], usage: { prompt_tokens: 120, completion_tokens: 30, total_tokens: 150 } }) + '\n\n');
      }
      res.write('data: [DONE]\n\n');
      res.end();
      return;
    }
    const payload = {
      choices: [{ message: { role: 'assistant', content: lastContent.includes('Summarize this earlier') ? '- Ringkasan rapi' : `ok:${parsed.messages.length}` } }],
    };
    if (!lastContent.includes('no-usage')) {
      payload.usage = { prompt_tokens: 200, completion_tokens: 50, total_tokens: 250 };
    }
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify(payload));
  });
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

try {
  const client = new LLMClient({ baseURL: `http://127.0.0.1:${port}/v1`, apiKey: 'k', model: 'openai/gpt-4o-mini' });

  // Non-stream dengan usage resmi
  let seen = null;
  await client.chat([{ role: 'user', content: 'hi' }], undefined, { onUsage: (u) => { seen = u; } });
  assert.equal(seen.totalTokens, 250);
  assert.equal(seen.estimated, false);

  // SSE dengan usage chunk
  seen = null;
  await client.chat([{ role: 'user', content: 'hi' }], undefined, { onDelta: () => {}, onUsage: (u) => { seen = u; } });
  assert.equal(seen.totalTokens, 150);
  assert.equal(seen.estimated, false);

  // SSE tanpa usage → fallback estimasi
  seen = null;
  await client.chat([{ role: 'user', content: 'no-usage please' }], undefined, { onDelta: () => {}, onUsage: (u) => { seen = u; } });
  assert.equal(seen.estimated, true);
  assert.ok(seen.totalTokens > 0);

  // 4. E2E REPL: 3 turn → /stats → /compact → /stats
  const bin = path.resolve('Proyek/agentcli/bin/agentcli.js');
  const env = { ...process.env, AGENTCLI_HOME: tmp, OPENAI_API_KEY: 'k' };
  const replRun = await runChild(
    'node',
    [bin, '--provider', 'openai', '--base-url', `http://127.0.0.1:${port}/v1`, '--model', 'gpt-4o-mini', '--no-stream', '--repl'],
    { input: 'pesan satu\npesan dua\npesan tiga\n/stats\n/compact fokus inti\n/exit\n', env },
  );
  assert.equal(replRun.status, 0, replRun.stderr);
  assert.match(replRun.stdout, /request\s*: 3/);
  assert.match(replRun.stdout, /total token\s*: 750/);
  assert.match(replRun.stdout, /konteks dipadatkan:/);

  // 5. TUI: /stats + footer token + /compact
  const NM = new URL('../Proyek/agentcli/node_modules/', import.meta.url);
  const React = (await import(new URL('react/index.js', NM).href)).default;
  const { render } = await import(new URL('ink/build/index.js', NM).href);
  const { App } = await import('../Proyek/agentcli/src/interfaces/tui/tui.mjs');

  class FakeStdin extends EventEmitter {
    isTTY = true; #buf = [];
    setRawMode() {} setEncoding() {} resume() {} pause() {} ref() {} unref() {}
    pushKey(s) { this.#buf.push(s); this.emit('readable'); }
    read() { return this.#buf.shift() ?? null; }
  }
  class FakeStdout extends EventEmitter {
    isTTY = true; columns = 110; rows = 30; chunks = [];
    write(c) { this.chunks.push(String(c)); return true; }
  }

  const stdin = new FakeStdin();
  const stdout = new FakeStdout();
  const inst = render(
    React.createElement(App, { client, cwd: tmp, stream: false }),
    { stdin, stdout, exitOnCtrlC: false },
  );
  const wait = (ms = 90) => new Promise((r) => setTimeout(r, ms));
  await wait();
  stdin.pushKey('turn a\r'); await wait(120);
  stdin.pushKey('turn b\r'); await wait(120);
  stdin.pushKey('turn c\r'); await wait(120);
  stdin.pushKey('/stats\r'); await wait(100);
  stdin.pushKey('/compact\r'); await wait(150);
  const out = stdout.chunks.join('');
  assert.match(out, /750 tok/, 'footer atau stats TUI harus menampilkan 750 tok');
  assert.match(out, /konteks dipadatkan:/, '/compact di TUI harus memadatkan konteks');
  inst.unmount();

  console.log('PASS test_agentcli_usage_compact');
} finally {
  server.close();
  rmSync(tmp, { recursive: true, force: true });
}
