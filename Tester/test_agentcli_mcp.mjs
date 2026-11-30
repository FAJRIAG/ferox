/**
 * Test Slice 6: MCP stdio JSON-RPC client (`mcp.js`, `/mcp`, integrasi `tools.js`, headless & TUI).
 */
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { EventEmitter } from 'node:events';

const tmp = mkdtempSync(path.join(tmpdir(), 'agentcli-mcp-'));
const proj = path.join(tmp, 'proj');
mkdirSync(path.join(proj, '.agentcli'), { recursive: true });
process.env.AGENTCLI_HOME = tmp;

const { configDir } = await import('../Proyek/agentcli/src/infrastructure/config/paths.js');
const { loadMcpConfig, McpManager } = await import('../Proyek/agentcli/src/infrastructure/mcp/stdio-mcp-manager.js');
const { executeTool } = await import('../Proyek/agentcli/src/interfaces/cli/container.js');

// Stub MCP stdio server minimal (JSON-RPC 2.0 newline-delimited)
const fakeServerPath = path.join(tmp, 'fake-mcp-server.mjs');
writeFileSync(fakeServerPath, `
import readline from 'node:readline';
const rl = readline.createInterface({ input: process.stdin });
rl.on('line', (line) => {
  if (!line.trim()) return;
  const req = JSON.parse(line);
  if (req.id == null) return; // notification
  let result;
  if (req.method === 'initialize') {
    result = { protocolVersion: '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'calc', version: '1.0' } };
  } else if (req.method === 'tools/list') {
    result = {
      tools: [
        {
          name: 'add',
          description: 'Add two numbers',
          inputSchema: { type: 'object', properties: { a: { type: 'number' }, b: { type: 'number' } }, required: ['a', 'b'] },
        },
        {
          name: 'boom',
          description: 'Always returns MCP tool error',
          inputSchema: { type: 'object', properties: {} },
        },
      ],
    };
  } else if (req.method === 'tools/call') {
    if (req.params.name === 'add') {
      const sum = Number(req.params.arguments.a) + Number(req.params.arguments.b);
      result = { content: [{ type: 'text', text: String(sum) }] };
    } else if (req.params.name === 'boom') {
      result = { isError: true, content: [{ type: 'text', text: 'bad input' }] };
    }
  }
  process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: req.id, result }) + '\\n');
});
`);

function runChild(cmd, args, { cwd, env }) {
  return new Promise((resolve) => {
    const child = spawn(cmd, args, { cwd, env, stdio: ['ignore', 'pipe', 'pipe'] });
    let stdout = '', stderr = '';
    child.stdout.on('data', (c) => { stdout += c; });
    child.stderr.on('data', (c) => { stderr += c; });
    child.on('close', (status) => resolve({ status, stdout, stderr }));
  });
}

try {
  // 1. Config merge: proyek menimpa global + server rusak tetap terisolasi
  mkdirSync(configDir(), { recursive: true });
  writeFileSync(path.join(configDir(), 'mcp.json'), JSON.stringify({
    mcpServers: {
      calc: { command: 'node', args: ['/tidak/ada.mjs'] },
      broken: { command: 'command-yang-tidak-ada-xyz-999' },
    },
  }));
  writeFileSync(path.join(proj, '.agentcli', 'mcp.json'), JSON.stringify({
    mcpServers: {
      calc: { command: 'node', args: [fakeServerPath] },
    },
  }));

  const cfg = loadMcpConfig(proj);
  assert.equal(cfg.servers.calc.args[0], fakeServerPath, 'config proyek harus menimpa global');
  assert.ok(cfg.servers.broken, 'server global lain tetap ikut terbaca');

  // 2. McpManager handshake, discovery, callTool, isError, dan isolasi server rusak
  const mgr = await McpManager.create(proj);
  try {
    const defs = mgr.toolDefs();
    assert.ok(defs.some((d) => d.function.name === 'mcp__calc__add'));
    assert.ok(mgr.isMcpTool('mcp__calc__add'));
    assert.equal(await executeTool('mcp__calc__add', { a: 17, b: 25 }, {
      cwd: proj, confirm: async () => true, mcp: mgr,
    }), '42');
    assert.equal(await executeTool('mcp__calc__boom', {}, {
      cwd: proj, confirm: async () => true, mcp: mgr,
    }), 'ERROR: bad input');
    const status = mgr.formatStatus();
    assert.match(status, /● calc \(terhubung, 2 tool\)/);
    assert.match(status, /✗ broken \(gagal:/);
  } finally {
    mgr.closeAll();
  }

  // 3. E2E headless dengan LLM stub memanggil tool MCP `mcp__calc__add`
  let receivedTools = [];
  const server = http.createServer((req, res) => {
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      const parsed = JSON.parse(body);
      receivedTools = parsed.tools ?? [];
      const last = parsed.messages.at(-1);
      res.writeHead(200, { 'content-type': 'application/json' });
      if (last.role === 'tool') {
        res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: `hasil=${last.content}` } }] }));
      } else {
        res.end(JSON.stringify({
          choices: [{
            message: {
              role: 'assistant',
              content: null,
              tool_calls: [{ id: 'mc1', type: 'function', function: { name: 'mcp__calc__add', arguments: '{"a":10,"b":32}' } }],
            },
          }],
        }));
      }
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;

  try {
    const bin = path.resolve('Proyek/agentcli/bin/agentcli.js');
    const env = { ...process.env, AGENTCLI_HOME: tmp, OPENAI_API_KEY: 'k' };
    const r = await runChild(
      'node',
      [bin, '--provider', 'openai', '--base-url', `http://127.0.0.1:${port}/v1`, '--model', 'stub', '--no-stream', '-p', 'hitung 10+32'],
      { cwd: proj, env },
    );
    assert.equal(r.status, 0, r.stderr);
    assert.match(r.stdout, /hasil=42/);
    assert.ok(receivedTools.some((t) => t.function.name === 'mcp__calc__add'));
  } finally {
    server.close();
  }

  // 4. TUI `/mcp` command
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
  const stubClient = { baseURL: 'http://stub.local/v1', model: 'stub/mcp', async chat() { return { role: 'assistant', content: 'ok' }; } };
  const inst = render(
    React.createElement(App, { client: stubClient, cwd: proj, stream: false }),
    { stdin, stdout, exitOnCtrlC: false },
  );
  await new Promise((r) => setTimeout(r, 150));
  stdin.pushKey('/mcp\r');
  await new Promise((r) => setTimeout(r, 200));
  assert.match(stdout.chunks.join(''), /mcp__calc__add/);
  inst.unmount();

  console.log('PASS test_agentcli_mcp');
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
