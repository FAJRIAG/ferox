/**
 * Test Slice 2: Picker & filter interaktif `/model` di TUI.
 */
import assert from 'node:assert/strict';
import http from 'node:http';
import { EventEmitter } from 'node:events';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const tmp = mkdtempSync(path.join(tmpdir(), 'agentcli-model-'));
process.env.AGENTCLI_HOME = tmp;

const NM = new URL('../Proyek/agentcli/node_modules/', import.meta.url);
const React = (await import(new URL('react/index.js', NM).href)).default;
const { render } = await import(new URL('ink/build/index.js', NM).href);
const { App } = await import('../Proyek/agentcli/src/interfaces/tui/tui.mjs');
const { LLMClient } = await import('../Proyek/agentcli/src/infrastructure/llm/openai-client.js');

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

const wait = (ms = 80) => new Promise((r) => setTimeout(r, ms));
let failModels = false;

const server = http.createServer((req, res) => {
  if (req.url === '/v1/models') {
    if (failModels) {
      res.writeHead(404);
      res.end('not found');
      return;
    }
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({
      data: [
        { id: 'anthropic/claude-sonnet-4-5' },
        { id: 'google/gemini-2.5-flash' },
        { id: 'openai/gpt-4o' },
        { id: 'openai/gpt-4o-mini' },
      ],
    }));
    return;
  }
  res.writeHead(404);
  res.end();
});

await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

try {
  const client = new LLMClient({
    baseURL: `http://127.0.0.1:${port}/v1`,
    apiKey: 'k',
    model: 'openai/gpt-4o-mini',
  });
  const stdin = new FakeStdin();
  const stdout = new FakeStdout();
  const inst = render(
    React.createElement(App, { client, cwd: tmp, stream: false }),
    { stdin, stdout, exitOnCtrlC: false },
  );
  await wait(80);

  // 1. /model buka picker → panah bawah sekali (pilih item #2: google/gemini-2.5-flash) → Enter
  stdin.pushKey('/model\r');
  await wait(120);
  assert.match(stdout.chunks.join(''), /Pilih model/, 'picker harus terbuka');
  stdin.pushKey('\x1b[B'); // ArrowDown
  await wait(50);
  stdin.pushKey('\r');
  await wait(80);
  assert.equal(client.model, 'google/gemini-2.5-flash', 'panah bawah + enter harus memilih item kedua');

  // 2. /model buka picker → ketik filter "claude" → Enter
  stdin.pushKey('/model\r');
  await wait(120);
  stdin.pushKey('claude\r');
  await wait(80);
  assert.equal(client.model, 'anthropic/claude-sonnet-4-5', 'filter live + enter harus memilih claude');

  // 3. /model buka picker → Esc batal (model tidak berubah)
  stdin.pushKey('/model\r');
  await wait(120);
  stdin.pushKey('\x1b');
  await wait(80);
  assert.equal(client.model, 'anthropic/claude-sonnet-4-5', 'esc harus membatalkan tanpa mengganti model');

  // 4. Exact match langsung ganti tanpa picker
  stdin.pushKey('/model openai/gpt-4o\r');
  await wait(100);
  assert.equal(client.model, 'openai/gpt-4o');

  // 5. Fallback saat provider tidak mendukung /models: ID manual tetap berhasil
  failModels = true;
  stdin.pushKey('/model custom/local-model\r');
  await wait(100);
  assert.equal(client.model, 'custom/local-model');

  inst.unmount();
  console.log('PASS test_agentcli_tui_model');
} finally {
  server.close();
  rmSync(tmp, { recursive: true, force: true });
}
