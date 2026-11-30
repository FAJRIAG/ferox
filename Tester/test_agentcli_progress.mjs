/**
 * Test visibilitas proses live agent (TUI ActivityPanel + SSE reasoning/tool_calls + async run_bash streaming).
 */
import assert from 'node:assert/strict';
import http from 'node:http';
import { EventEmitter } from 'node:events';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const tmp = mkdtempSync(path.join(tmpdir(), 'agentcli-progress-'));
process.env.AGENTCLI_HOME = tmp;

const { LLMClient } = await import('../Proyek/agentcli/src/infrastructure/llm/openai-client.js');
const { App } = await import('../Proyek/agentcli/src/interfaces/tui/tui.mjs');
const NM = new URL('../Proyek/agentcli/node_modules/', import.meta.url);
const React = (await import(new URL('react/index.js', NM).href)).default;
const { render } = await import(new URL('ink/build/index.js', NM).href);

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

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// 1. Server SSE yang mengirim reasoning_content → tool_call run_bash → jawaban akhir
let round = 0;
const server = http.createServer(async (req, res) => {
  let body = '';
  for await (const c of req) body += c;
  round += 1;
  res.writeHead(200, { 'content-type': 'text/event-stream' });

  if (round === 1) {
    res.write('data: ' + JSON.stringify({ choices: [{ delta: { reasoning_content: 'menganalisis perintah user' } }] }) + '\n\n');
    await wait(90);
    res.write('data: ' + JSON.stringify({
      choices: [{
        delta: {
          tool_calls: [{ index: 0, id: 'call_bash', function: { name: 'run_bash', arguments: '{"command":' } }],
        },
      }],
    }) + '\n\n');
    await wait(90);
    res.write('data: ' + JSON.stringify({
      choices: [{
        delta: {
          tool_calls: [{ index: 0, function: { arguments: '"echo baris-live-1 && sleep 0.15 && echo baris-live-2"}' } }],
        },
      }],
    }) + '\n\n');
    res.write('data: [DONE]\n\n');
    res.end();
    return;
  }

  res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: 'Selesai ' } }] }) + '\n\n');
  await wait(80);
  res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: 'menjalankan perintah.' } }] }) + '\n\n');
  res.write('data: [DONE]\n\n');
  res.end();
});

await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

try {
  const client = new LLMClient({
    baseURL: `http://127.0.0.1:${port}/v1`,
    apiKey: 'k',
    model: 'deepseek/deepseek-reasoner',
  });

  const stdin = new FakeStdin();
  const stdout = new FakeStdout();
  const inst = render(
    React.createElement(App, { client, cwd: tmp, stream: true }),
    { stdin, stdout, exitOnCtrlC: false },
  );
  await wait(80);

  stdin.pushKey('cek proses live\r');
  await wait(800);

  const output = stdout.chunks.join('');
  assert.match(output, /ronde 1\/25/, 'harus menampilkan nomor ronde aktif');
  assert.match(output, /Model berpikir/, 'harus menampilkan fase berpikir saat reasoning_content mengalir');
  assert.match(output, /menganalisis perintah user/, 'harus menampilkan isi reasoning live');
  assert.match(output, /Menyiapkan tool: run_bash/, 'harus menampilkan persiapan tool saat argumen mengalir');
  assert.match(output, /Menjalankan ⚙ run_bash/, 'harus menampilkan tool yang sedang dijalankan');
  assert.match(output, /baris-live-1/, 'harus menampilkan output live dari run_bash async');
  assert.match(output, /Selesai menjalankan perintah\./, 'jawaban akhir harus ter-render');

  inst.unmount();
  console.log('PASS test_agentcli_progress');
} finally {
  server.close();
  rmSync(tmp, { recursive: true, force: true });
}
