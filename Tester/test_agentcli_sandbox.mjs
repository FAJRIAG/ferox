/**
 * Test Slice 7: Sandbox `run_bash` (macOS Seatbelt / sanitasi env / policy guard / `/sandbox`).
 */
import assert from 'node:assert/strict';
import { mkdtempSync, existsSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';

const sandboxWork = mkdtempSync(path.join(tmpdir(), 'agentcli-sb-work-'));
const sandboxOutside = mkdtempSync(path.join(tmpdir(), 'agentcli-sb-out-'));
process.env.AGENTCLI_HOME = sandboxWork;

const { sanitizedEnv, checkSandboxPolicy } = await import('../Proyek/agentcli/src/domain/policy/security.js');
const { detectSandboxBackend, execSandboxed } = await import('../Proyek/agentcli/src/infrastructure/tools/os-sandbox.js');
const { executeTool } = await import('../Proyek/agentcli/src/interfaces/cli/container.js');

try {
  // 1. Sanitasi env membuang variabel rahasia, mempertahankan PATH / var biasa
  const cleaned = sanitizedEnv({
    PATH: '/usr/bin',
    OPENAI_API_KEY: 'sk-secret',
    MY_SECRET_VAL: '123',
    GITHUB_TOKEN: 'ghp_xxx',
    SAFE_VAR: 'ok',
  });
  assert.equal(cleaned.PATH, '/usr/bin');
  assert.equal(cleaned.SAFE_VAR, 'ok');
  assert.equal(cleaned.OPENAI_API_KEY, undefined);
  assert.equal(cleaned.MY_SECRET_VAL, undefined);
  assert.equal(cleaned.GITHUB_TOKEN, undefined);

  // 2. Policy guard lintas OS menolak akses kredensial & sudo
  assert.ok(checkSandboxPolicy('cat ~/.ssh/id_rsa'));
  assert.ok(checkSandboxPolicy('sudo ls'));
  assert.ok(checkSandboxPolicy('cat /etc/shadow'));
  assert.equal(checkSandboxPolicy('echo hello'), null);

  // 3. Eksekusi dalam sandbox:
  //    - Tulis di dalam cwd diizinkan
  process.env.OPENAI_API_KEY = 'sk-should-not-leak';
  const insideFile = path.join(sandboxWork, 'ok.txt');
  const rInside = await executeTool('run_bash', { command: `echo "inside-ok" > "${insideFile}" && echo "KEY=$OPENAI_API_KEY"` }, {
    cwd: sandboxWork,
    confirm: async () => true,
    sandbox: true,
  });
  assert.equal(readFileSync(insideFile, 'utf8').trim(), 'inside-ok');
  assert.match(rInside, /^KEY=$/m, 'OPENAI_API_KEY tidak boleh bocor ke proses sandbox');

  //    - Tulis di luar cwd ditolak oleh Seatbelt macOS
  const backend = detectSandboxBackend();
  if (backend === 'macos-seatbelt' || backend === 'linux-bwrap') {
    const outsideFile = path.join(sandboxOutside, 'escape.txt');
    const rOutside = execSandboxed(`echo "escaped" > "${outsideFile}"`, { cwd: sandboxWork });
    assert.equal(existsSync(outsideFile), false, `backend ${backend} wajib memblokir tulis di luar cwd`);
    assert.match(rOutside, /exit [1-9]|Operation not permitted|Read-only/i);
  }

  //    - Policy block lewat executeTool
  const rSsh = await executeTool('run_bash', { command: 'ls ~/.ssh' }, {
    cwd: sandboxWork, confirm: async () => true, sandbox: true,
  });
  assert.match(rSsh, /SANDBOX BLOCKED/);

  // 4. TUI `/sandbox on` & `/sandbox off` + badge di footer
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
  const stubClient = { baseURL: 'http://stub.local/v1', model: 'stub/sb', async chat() { return { role: 'assistant', content: 'ok' }; } };
  const inst = render(
    React.createElement(App, { client: stubClient, cwd: sandboxWork, stream: false }),
    { stdin, stdout, exitOnCtrlC: false },
  );
  const wait = (ms = 80) => new Promise((r) => setTimeout(r, ms));
  await wait();
  stdin.pushKey('/sandbox on\r');
  await wait(100);
  assert.match(stdout.chunks.join(''), /sandbox run_bash: AKTIF/);
  assert.match(stdout.chunks.join(''), /· sandbox/);
  stdin.pushKey('/sandbox off\r');
  await wait(100);
  assert.match(stdout.chunks.join(''), /sandbox run_bash: nonaktif/);
  inst.unmount();

  console.log(`PASS test_agentcli_sandbox (backend=${backend})`);
} finally {
  rmSync(sandboxWork, { recursive: true, force: true });
  rmSync(sandboxOutside, { recursive: true, force: true });
}
