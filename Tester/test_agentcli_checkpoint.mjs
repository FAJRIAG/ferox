/**
 * Test Slice 4: Checkpointing & undo (`/checkpoints`, `/undo [no]`).
 */
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';

const tmp = mkdtempSync(path.join(tmpdir(), 'agentcli-cp-'));
process.env.AGENTCLI_HOME = tmp;

const { CheckpointStore } = await import('../Proyek/agentcli/src/infrastructure/persistence/file-checkpoint-repo.js');
const { executeTool } = await import('../Proyek/agentcli/src/interfaces/cli/container.js');

try {
  // 1. Unit CheckpointStore: edit beruntun dalam 1 turn + buat file baru + cascade undo + persist
  const f1 = path.join(tmp, 'app.txt');
  const f2 = path.join(tmp, 'new.txt');
  writeFileSync(f1, 'v0\n');

  const store = new CheckpointStore('sess-cp-1');
  const convo = [{ role: 'system', content: 'sys' }];

  // Turn 1: edit f1 dua kali + buat f2
  store.beginTurn('ubah app dan buat new', convo.length);
  convo.push({ role: 'user', content: 'turn 1' }, { role: 'assistant', content: 'ok 1' });
  await executeTool('edit_file', { path: 'app.txt', old_string: 'v0', new_string: 'v1' }, {
    cwd: tmp, confirm: async () => true, onBeforeWrite: (p) => store.captureFile(p),
  });
  await executeTool('edit_file', { path: 'app.txt', old_string: 'v1', new_string: 'v2' }, {
    cwd: tmp, confirm: async () => true, onBeforeWrite: (p) => store.captureFile(p),
  });
  await executeTool('write_file', { path: 'new.txt', content: 'baru\n' }, {
    cwd: tmp, confirm: async () => true, onBeforeWrite: (p) => store.captureFile(p),
  });
  store.commitTurn();
  assert.equal(readFileSync(f1, 'utf8'), 'v2\n');
  assert.equal(existsSync(f2), true);

  // Turn 2: edit f1 lagi ke v3
  store.beginTurn('ubah app ke v3', convo.length);
  convo.push({ role: 'user', content: 'turn 2' }, { role: 'assistant', content: 'ok 2' });
  await executeTool('edit_file', { path: 'app.txt', old_string: 'v2', new_string: 'v3' }, {
    cwd: tmp, confirm: async () => true, onBeforeWrite: (p) => store.captureFile(p),
  });
  store.commitTurn();
  assert.equal(readFileSync(f1, 'utf8'), 'v3\n');

  // Persistensi: instance baru dengan sessionId sama memuat kedua checkpoint
  const reloaded = new CheckpointStore('sess-cp-1');
  assert.equal(reloaded.list().length, 2);

  // Undo terakhir (turn 2 saja): f1 balik ke v2, f2 tetap ada, convo mundur ke turn 1
  const u1 = reloaded.undo(null, convo);
  assert.equal(u1.ok, true);
  assert.equal(readFileSync(f1, 'utf8'), 'v2\n');
  assert.equal(existsSync(f2), true);
  assert.equal(convo.length, 3);

  // Undo turn 1: f1 balik ke v0, f2 terhapus, convo tinggal system prompt
  const u2 = reloaded.undo(1, convo);
  assert.equal(u2.ok, true);
  assert.equal(readFileSync(f1, 'utf8'), 'v0\n');
  assert.equal(existsSync(f2), false);
  assert.equal(convo.length, 1);

  // Undo saat kosong
  const uEmpty = reloaded.undo();
  assert.equal(uEmpty.ok, false);

  // 2. E2E TUI: model membuat & mengedit file → /checkpoints → /undo memulihkan disk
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

  const targetFile = path.join(tmp, 'hello.js');
  const createdFile = path.join(tmp, 'extra.js');
  writeFileSync(targetFile, 'const x = 1;\n');

  const stubClient = {
    baseURL: 'http://stub.local/v1',
    model: 'stub/cp',
    async chat(messages) {
      const last = messages.at(-1);
      if (last.role === 'tool') return { role: 'assistant', content: 'selesai ubah file' };
      return {
        role: 'assistant',
        content: null,
        tool_calls: [
          {
            id: 'tc1',
            type: 'function',
            function: { name: 'edit_file', arguments: JSON.stringify({ path: 'hello.js', old_string: '1', new_string: '99' }) },
          },
          {
            id: 'tc2',
            type: 'function',
            function: { name: 'write_file', arguments: JSON.stringify({ path: 'extra.js', content: '// baru\n' }) },
          },
        ],
      };
    },
  };

  const stdin = new FakeStdin();
  const stdout = new FakeStdout();
  const inst = render(
    React.createElement(App, { client: stubClient, cwd: tmp, stream: false }),
    { stdin, stdout, exitOnCtrlC: false },
  );
  const wait = (ms = 100) => new Promise((r) => setTimeout(r, ms));
  await wait();

  stdin.pushKey('ubah hello dan buat extra\r');
  await wait(150);
  assert.equal(readFileSync(targetFile, 'utf8'), 'const x = 99;\n');
  assert.equal(existsSync(createdFile), true);

  stdin.pushKey('/checkpoints\r');
  await wait(80);
  assert.match(stdout.chunks.join(''), /hello\.js/);

  stdin.pushKey('/undo\r');
  await wait(120);
  assert.equal(readFileSync(targetFile, 'utf8'), 'const x = 1;\n', '/undo di TUI harus mengembalikan hello.js');
  assert.equal(existsSync(createdFile), false, '/undo di TUI harus menghapus extra.js');
  assert.match(stdout.chunks.join(''), /undo berhasil/);

  inst.unmount();
  console.log('PASS test_agentcli_checkpoint');
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
