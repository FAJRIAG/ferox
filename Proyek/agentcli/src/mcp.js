/**
 * Klien MCP (Model Context Protocol) berbasis stdio JSON-RPC 2.0 zero-dependency.
 *
 * Sumber konfigurasi (proyek menimpa global untuk nama server yang sama):
 *   1. ~/.config/agentcli/mcp.json      (global, menghormati AGENTCLI_HOME)
 *   2. <cwd>/.agentcli/mcp.json         (proyek)
 *
 * Format konfigurasi (kompatibel Claude / Cursor / Gemini CLI):
 *   {
 *     "mcpServers": {
 *       "nama": { "command": "node", "args": ["server.js"], "env": { ... } }
 *     }
 *   }
 *
 * Semua tool dari server MCP diekspos ke LLM sebagai `mcp__<server>__<tool>`
 * agar tidak pernah bertabrakan dengan tool bawaan agentcli.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { configDir } from './config.js';

const REQUEST_TIMEOUT_MS = 20_000;

/** Sanitasi segmen nama fungsi agar valid untuk OpenAI tool calling (`[a-zA-Z0-9_-]`). */
function sanitizeName(s) {
  return String(s ?? '').replace(/[^a-zA-Z0-9_-]/g, '_');
}

/**
 * Baca & gabungkan konfigurasi MCP global dan proyek.
 *
 * @param {string} cwd
 * @returns {{servers: Record<string, {command: string, args?: string[], env?: object, cwd?: string, source: string}>, sources: string[]}}
 */
export function loadMcpConfig(cwd) {
  const candidates = [
    path.join(configDir(), 'mcp.json'),
    path.join(cwd, '.agentcli', 'mcp.json'),
  ];
  const servers = {};
  const sources = [];
  for (const file of candidates) {
    let parsed;
    try {
      parsed = JSON.parse(readFileSync(file, 'utf8'));
    } catch {
      continue; // file tidak ada atau bukan JSON valid
    }
    const map = parsed?.mcpServers;
    if (!map || typeof map !== 'object') continue;
    sources.push(file);
    for (const [name, cfg] of Object.entries(map)) {
      if (!cfg || typeof cfg.command !== 'string' || !cfg.command.trim()) continue;
      servers[name] = {
        command: cfg.command,
        args: Array.isArray(cfg.args) ? cfg.args.map(String) : [],
        env: cfg.env && typeof cfg.env === 'object' ? cfg.env : {},
        cwd: typeof cfg.cwd === 'string' ? path.resolve(path.dirname(file), cfg.cwd) : cwd,
        source: file,
      };
    }
  }
  return { servers, sources };
}

/**
 * Satu koneksi klien MCP melalui stdio (newline-delimited JSON-RPC 2.0).
 */
export class McpServerClient {
  constructor(name, cfg) {
    this.name = name;
    this.cfg = cfg;
    this.proc = null;
    this.nextId = 1;
    this.pending = new Map();
    this.buf = '';
    this.stderr = '';
    this.tools = [];
    this.closed = false;
  }

  /** Mulai child process, handshake initialize, dan ambil daftar tool. */
  async connect() {
    this.proc = spawn(this.cfg.command, this.cfg.args, {
      cwd: this.cfg.cwd,
      env: { ...process.env, ...this.cfg.env },
      stdio: ['pipe', 'pipe', 'pipe'],
    });

    this.proc.stdout.setEncoding('utf8');
    this.proc.stdout.on('data', (chunk) => this.#onData(chunk));
    this.proc.stderr.setEncoding('utf8');
    this.proc.stderr.on('data', (chunk) => {
      if (this.stderr.length < 4000) this.stderr += chunk;
    });

    const failAll = (err) => {
      for (const [, p] of this.pending) {
        clearTimeout(p.timer);
        p.reject(err);
      }
      this.pending.clear();
    };
    this.proc.on('error', (err) => failAll(err));
    this.proc.on('exit', (code, sig) => {
      if (!this.closed) {
        const detail = this.stderr.trim() ? `: ${this.stderr.trim().slice(0, 200)}` : '';
        failAll(new Error(`MCP server "${this.name}" exited (${code ?? sig})${detail}`));
      }
    });

    await this.request('initialize', {
      protocolVersion: '2024-11-05',
      capabilities: {},
      clientInfo: { name: 'agentcli', version: '0.1.0' },
    });
    this.notify('notifications/initialized', {});

    const res = await this.request('tools/list', {});
    this.tools = Array.isArray(res?.tools) ? res.tools : [];
    return this.tools;
  }

  #onData(chunk) {
    this.buf += chunk;
    let nl;
    while ((nl = this.buf.indexOf('\n')) >= 0) {
      const line = this.buf.slice(0, nl).trim();
      this.buf = this.buf.slice(nl + 1);
      if (!line) continue;
      let msg;
      try { msg = JSON.parse(line); } catch { continue; } // abaikan noise log non-JSON
      if (msg.id == null) continue; // notifikasi server
      const entry = this.pending.get(msg.id);
      if (!entry) continue;
      this.pending.delete(msg.id);
      clearTimeout(entry.timer);
      if (msg.error) {
        entry.reject(new Error(`MCP ${this.name}: ${msg.error.message || JSON.stringify(msg.error)}`));
      } else {
        entry.resolve(msg.result);
      }
    }
  }

  /** Kirim JSON-RPC request dan tunggu balasannya. */
  request(method, params, timeoutMs = REQUEST_TIMEOUT_MS) {
    if (!this.proc || this.closed) {
      return Promise.reject(new Error(`MCP server "${this.name}" is not connected`));
    }
    const id = this.nextId++;
    const line = JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n';
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`MCP ${this.name} timeout on ${method}`));
      }, timeoutMs);
      this.pending.set(id, { resolve, reject, timer });
      try {
        this.proc.stdin.write(line);
      } catch (err) {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(err);
      }
    });
  }

  /** Kirim JSON-RPC notification (tanpa id & tanpa menunggu respons). */
  notify(method, params) {
    if (!this.proc || this.closed) return;
    try {
      this.proc.stdin.write(JSON.stringify({ jsonrpc: '2.0', method, params }) + '\n');
    } catch { /* ignore */ }
  }

  /** Panggil satu tool MCP dan konversi blok content menjadi string. */
  async callTool(toolName, args) {
    const res = await this.request('tools/call', { name: toolName, arguments: args ?? {} });
    const parts = [];
    for (const block of res?.content ?? []) {
      if (block.type === 'text' && block.text != null) parts.push(String(block.text));
      else if (block.type === 'resource' && block.resource?.text != null) parts.push(String(block.resource.text));
      else parts.push(JSON.stringify(block));
    }
    const text = parts.join('\n') || (res ? JSON.stringify(res) : '(no output)');
    return res?.isError ? `ERROR: ${text}` : text;
  }

  /** Tutup child process secara bersih. */
  close() {
    this.closed = true;
    for (const [, p] of this.pending) {
      clearTimeout(p.timer);
      p.reject(new Error('MCP client closed'));
    }
    this.pending.clear();
    if (this.proc) {
      try { this.proc.stdin.end(); } catch { /* ignore */ }
      try { this.proc.kill('SIGTERM'); } catch { /* ignore */ }
      this.proc = null;
    }
  }
}

/**
 * Pengelola semua server MCP yang aktif untuk satu sesi agentcli.
 */
export class McpManager {
  constructor(cwd) {
    this.cwd = cwd;
    this.clients = new Map();
    this.toolMap = new Map();
    this.serverStates = [];
    this.sources = [];
  }

  /**
   * Buat manager dan langsung hubungkan semua server dari mcp.json (jika ada).
   * Bila tidak ada mcp.json, tidak ada proses apa pun yang di-spawn.
   *
   * @param {string} cwd
   * @returns {Promise<McpManager>}
   */
  static async create(cwd) {
    const mgr = new McpManager(cwd);
    await mgr.reload();
    return mgr;
  }

  /** Muat ulang konfigurasi dan hubungkan ulang seluruh server MCP. */
  async reload() {
    this.closeAll();
    const { servers, sources } = loadMcpConfig(this.cwd);
    this.sources = sources;
    const entries = Object.entries(servers);
    if (!entries.length) return;

    await Promise.all(entries.map(async ([name, cfg]) => {
      const client = new McpServerClient(name, cfg);
      try {
        const tools = await client.connect();
        this.clients.set(name, client);
        const toolNames = [];
        for (const t of tools) {
          const qualified = `mcp__${sanitizeName(name)}__${sanitizeName(t.name)}`;
          this.toolMap.set(qualified, { serverName: name, toolName: t.name, client, schema: t });
          toolNames.push(qualified);
        }
        this.serverStates.push({ name, status: 'connected', tools: toolNames, source: cfg.source });
      } catch (err) {
        client.close();
        this.serverStates.push({ name, status: 'error', error: err.message, tools: [], source: cfg.source });
      }
    }));
  }

  /** Definisi tool format OpenAI siap digabung dengan TOOL_DEFS. */
  toolDefs() {
    const defs = [];
    for (const [qualified, entry] of this.toolMap) {
      const schema = entry.schema?.inputSchema;
      defs.push({
        type: 'function',
        function: {
          name: qualified,
          description: `[MCP ${entry.serverName}] ${entry.schema?.description || entry.toolName}`,
          parameters: schema && typeof schema === 'object'
            ? schema
            : { type: 'object', properties: {} },
        },
      });
    }
    return defs;
  }

  /** @param {string} name */
  isMcpTool(name) {
    return this.toolMap.has(name);
  }

  /** Eksekusi satu MCP tool berdasarkan nama ter-kualifikasi `mcp__<server>__<tool>`. */
  async callTool(name, args) {
    const entry = this.toolMap.get(name);
    if (!entry) return `ERROR: unknown MCP tool "${name}"`;
    return await entry.client.callTool(entry.toolName, args);
  }

  /** Format status untuk perintah `/mcp`. */
  formatStatus() {
    if (!this.serverStates.length) {
      return [
        'belum ada server MCP terkonfigurasi',
        `tambahkan mcpServers di ${path.join(configDir(), 'mcp.json')} atau .agentcli/mcp.json`,
      ].join('\n');
    }
    const lines = [];
    for (const s of this.serverStates) {
      if (s.status === 'connected') {
        lines.push(`● ${s.name} (terhubung, ${s.tools.length} tool) — ${s.source}`);
        if (s.tools.length) lines.push(`  tools: ${s.tools.join(', ')}`);
      } else {
        lines.push(`✗ ${s.name} (gagal: ${s.error}) — ${s.source}`);
      }
    }
    lines.push('muat ulang: /mcp reload');
    return lines.join('\n');
  }

  /** Matikan semua child process server MCP. */
  closeAll() {
    for (const client of this.clients.values()) client.close();
    this.clients.clear();
    this.toolMap.clear();
    this.serverStates = [];
  }
}
