/**
 * Test Slice 1: Config terpadu (`AGENTCLI_HOME`), fix `skills.js`, dan persistensi sesi (`/resume`, `/sessions`, `--resume`).
 */
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { EventEmitter } from 'node:events';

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

const tmp = mkdtempSync(path.join(tmpdir(), 'agentcli-session-'));
process.env.AGENTCLI_HOME = tmp;

const { configDir } = await import('../Proyek/agentcli/src/infrastructure/config/paths.js');
const { discoverSkills } = await import('../Proyek/agentcli/src/infrastructure/skills/file-skill-repo.js');
const { createSessionId } = await import('../Proyek/agentcli/src/domain/conversation/session.js');
const { messagesToBlocks } = await import('../Proyek/agentcli/src/domain/conversation/message.js');
const {
  saveSession,
  listSessions,
  loadSession,
} = await import('../Proyek/agentcli/src/infrastructure/persistence/file-session-repo.js');

try {
  // 1. configDir menghormati AGENTCLI_HOME
  assert.equal(configDir(), path.join(tmp, '.config', 'agentcli'));

  // 2. skills.js membaca skill global dari configDir()/skills (bukan os.homedir langsung)
  const globalSkillDir = path.join(configDir(), 'skills', 'demo-global');
  mkdirSync(globalSkillDir, { recursive: true });
  writeFileSync(
    path.join(globalSkillDir, 'SKILL.md'),
    '---\nname: demo-global\ndescription: Global skill test\n---\nIsi global.\n',
  );
  const discovered = discoverSkills(tmp);
  assert.ok(discovered.some((s) => s.name === 'demo-global'), 'global skill harus terbaca dari AGENTCLI_HOME');

  // 3. Unit session: save, list, load (by number, exact id, prefix, latest), path traversal guard
  const id1 = createSessionId();
  saveSession({
    id: id1,
    cwd: '/tmp/proj-a',
    model: 'test/model-a',
    messages: [
      { role: 'system', content: 'sys' },
      { role: 'user', content: 'halo pertama' },
      { role: 'assistant', content: 'hai pertama' },
    ],
  });
  await new Promise((r) => setTimeout(r, 15));
  const id2 = createSessionId();
  saveSession({
    id: id2,
    cwd: '/tmp/proj-b',
    model: 'test/model-b',
    messages: [
      { role: 'system', content: 'sys' },
      { role: 'user', content: 'halo kedua' },
      { role: 'assistant', content: 'hai kedua' },
    ],
  });

  const list = listSessions();
  assert.equal(list.length, 2);
  assert.equal(list[0].id, id2, 'sesi terbaru harus di indeks 0');
  assert.equal(list[0].preview, 'halo kedua');
  assert.equal(loadSession('1')?.id, id2);
  assert.equal(loadSession('latest')?.id, id2);
  assert.equal(loadSession('2')?.id, id1);
  assert.equal(loadSession(id1)?.id, id1);
  assert.throws(() => saveSession({ id: '../evil', cwd: tmp, model: 'x', messages: [] }));

  // 4. messagesToBlocks konversi user/assistant/tool
  const blocks = messagesToBlocks([
    { role: 'system', content: 'sys' },
    { role: 'user', content: 'hi' },
    { role: 'assistant', content: 'ok', tool_calls: [{ id: 'c1', function: { name: 'list_dir', arguments: '{"path":"."}' } }] },
    { role: 'tool', tool_call_id: 'c1', content: 'd src' },
  ]);
  assert.equal(blocks.length, 3);
  assert.equal(blocks[2].kind, 'tool');
  assert.equal(blocks[2].name, 'list_dir');

  // 5. E2E REPL via stub HTTP server: simpan turn 1, lalu --resume di proses kedua dan pastikan konteks terkirim
  const receivedBodies = [];
  const server = http.createServer((req, res) => {
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      const parsed = JSON.parse(body);
      receivedBodies.push(parsed.messages);
      const lastUser = [...parsed.messages].reverse().find((m) => m.role === 'user')?.content ?? '';
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({
        choices: [{ message: { role: 'assistant', content: `balas(${parsed.messages.length}): ${lastUser}` } }],
      }));
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;
  const bin = path.resolve('Proyek/agentcli/bin/agentcli.js');
  const env = { ...process.env, AGENTCLI_HOME: tmp, OPENAI_API_KEY: 'test-key' };

  try {
    const run1 = await runChild(
      'node',
      [bin, '--provider', 'openai', '--base-url', `http://127.0.0.1:${port}/v1`, '--model', 'stub-m', '--no-stream', '--repl'],
      { input: 'rahasia-42\n/exit\n', env },
    );
    assert.equal(run1.status, 0, `run1 stderr: ${run1.stderr}`);
    assert.match(run1.stdout, /balas\(2\): rahasia-42/);

    const run2 = await runChild(
      'node',
      [bin, '--provider', 'openai', '--base-url', `http://127.0.0.1:${port}/v1`, '--model', 'stub-m', '--no-stream', '--repl', '--resume'],
      { input: 'ingat tadi?\n/sessions\n/exit\n', env },
    );
    assert.equal(run2.status, 0, `run2 stderr: ${run2.stderr}`);
    assert.match(run2.stdout, /sesi dimuat:/);
    assert.match(run2.stdout, /balas\(4\): ingat tadi\?/);
    assert.ok(
      receivedBodies[1].some((m) => m.role === 'user' && m.content === 'rahasia-42'),
      'sesi yang di-resume harus mengirim ulang riwayat turn sebelumnya',
    );
  } finally {
    server.close();
  }

  // 6. TUI component test: render App dengan resume='1', lalu /clear membuat sesi baru
  const NM = new URL('../Proyek/agentcli/node_modules/', import.meta.url);
  const React = (await import(new URL('react/index.js', NM).href)).default;
  const { render } = await import(new URL('ink/build/index.js', NM).href);
  const { App } = await import('../Proyek/agentcli/src/interfaces/tui/tui.mjs');

  class FakeStdin extends EventEmitter {
    isTTY = true;
    #buf = [];
    setRawMode() {}
    setEncoding() {}
    resume() {}
    pause() {}
    ref() {}
    unref() {}
    pushKey(s) { this.#buf.push(s); this.emit('readable'); }
    read() { return this.#buf.shift() ?? null; }
  }
  class FakeStdout extends EventEmitter {
    isTTY = true;
    columns = 100;
    rows = 30;
    chunks = [];
    write(c) { this.chunks.push(String(c)); return true; }
  }

  const stdin = new FakeStdin();
  const stdout = new FakeStdout();
  const stubClient = {
    baseURL: 'http://stub.local/v1',
    model: 'stub/tui',
    async chat(convo) {
      return { role: 'assistant', content: `tui-ok(${convo.length})` };
    },
  };
  const inst = render(
    React.createElement(App, { client: stubClient, cwd: tmp, stream: false, resume: '1' }),
    { stdin, stdout, exitOnCtrlC: false },
  );
  await new Promise((r) => setTimeout(r, 80));
  const initialOut = stdout.chunks.join('');
  assert.match(initialOut, /sesi dimuat:/, 'TUI --resume harus memuat sesi terbaru');
  assert.match(initialOut, /rahasia-42/, 'TUI --resume harus menampilkan pesan lama');

  stdin.pushKey('/sessions\r');
  await new Promise((r) => setTimeout(r, 80));
  assert.match(stdout.chunks.join(''), /halo kedua/);

  stdin.pushKey('/clear\r');
  await new Promise((r) => setTimeout(r, 80));
  stdin.pushKey('turn baru\r');
  await new Promise((r) => setTimeout(r, 120));
  assert.match(stdout.chunks.join(''), /tui-ok\(2\)/, '/clear harus mereset convo menjadi 2 pesan');

  stdin.pushKey(`/resume ${id1}\r`);
  await new Promise((r) => setTimeout(r, 100));
  assert.match(stdout.chunks.join(''), /halo pertama/, '/resume <id> di TUI harus memuat riwayat sesi');
  inst.unmount();

  console.log('PASS test_agentcli_session');
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
