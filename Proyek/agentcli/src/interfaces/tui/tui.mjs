// src/interfaces/tui/App.jsx
import React2, { useState, useCallback, useRef, useEffect } from "react";
import { Box as Box2, Text as Text2, Static, useInput as useInput2, useApp } from "ink";

// src/domain/conversation/message.js
function rollbackFailedTurn(messages) {
  while (messages.length > 1 && messages.at(-1).role !== "user") messages.pop();
  if (messages.length > 1 && messages.at(-1)?.role === "user") messages.pop();
}
function summarizeToolArgs(name, args = {}) {
  if (name === "run_bash") return args.command ?? "";
  if (name === "write_file" || name === "edit_file") return args.path ?? "";
  if (name === "skill") return args.name ?? "";
  if (name === "web_fetch") return args.url ?? "";
  if (name === "web_search") return args.query ?? "";
  return args.path ?? args.pattern ?? "";
}
function parseToolArguments(raw) {
  try {
    const parsed = JSON.parse(raw || "{}");
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}
function messagesToBlocks(messages) {
  const blocks = [];
  const callById = /* @__PURE__ */ new Map();
  for (const m of messages ?? []) {
    if (m.role === "user" && m.content) {
      blocks.push({ kind: "user", text: String(m.content) });
    } else if (m.role === "assistant") {
      if (m.content) blocks.push({ kind: "assistant", text: String(m.content) });
      for (const tc of m.tool_calls ?? []) {
        const args = parseToolArguments(tc.function?.arguments);
        callById.set(tc.id, { name: tc.function?.name ?? "tool", args });
      }
    } else if (m.role === "tool") {
      const meta = callById.get(m.tool_call_id) ?? { name: "tool", args: {} };
      const text = String(m.content ?? "");
      blocks.push({
        kind: "tool",
        name: meta.name,
        args: meta.args,
        result: text,
        error: text.startsWith("ERROR:")
      });
    }
  }
  return blocks;
}
function countUserTurns(messages) {
  return (messages ?? []).filter((m) => m.role === "user").length;
}

// src/application/run-turn.js
var MAX_TOOL_ROUNDS = 25;
var MAX_TOOL_RESULT_CHARS = 4e4;
async function runTurn(session, userText, {
  confirm,
  stream = true,
  autoSave = true,
  observer = {}
} = {}) {
  const { messages, client, cwd } = session;
  session.checkpoints?.beginTurn(userText, messages.length);
  messages.push({ role: "user", content: userText });
  try {
    for (let round = 0; round < MAX_TOOL_ROUNDS; round++) {
      const roundNo = round + 1;
      observer.onRoundStart?.({ round: roundNo, maxRounds: MAX_TOOL_ROUNDS });
      let streamedText = "";
      let reasoningText = "";
      const onDelta = stream ? (chunk) => {
        streamedText += chunk;
        observer.onDelta?.(chunk);
      } : void 0;
      const onReasoningDelta = (chunk) => {
        reasoningText += chunk;
        observer.onReasoningDelta?.(chunk);
      };
      const onToolCallDelta = (info) => {
        observer.onToolCallDelta?.(info);
      };
      const onUsage = (u) => {
        session.recordUsage(u);
        observer.onUsage?.(u);
      };
      const msg = await client.chat(messages, session.allTools(), {
        onDelta,
        onReasoningDelta,
        onToolCallDelta,
        onUsage
      });
      messages.push(msg);
      observer.onAssistantMessage?.(msg, streamedText, reasoningText);
      const validCalls = (msg.tool_calls ?? []).filter((c) => c?.function?.name);
      if (!validCalls.length) {
        if (autoSave) session.save();
        return { converged: true, rounds: roundNo };
      }
      for (let ci = 0; ci < validCalls.length; ci++) {
        const call = validCalls[ci];
        if (!call.id) call.id = `call_${roundNo}_${ci}`;
        const name = call.function.name;
        const args = parseToolArguments(call.function.arguments);
        const summary = summarizeToolArgs(name, args);
        observer.onToolStart?.({ name, args, summary, round: roundNo });
        const t0 = Date.now();
        let result;
        let error = false;
        try {
          result = await session.ports.executeTool(name, args, {
            cwd,
            confirm,
            onBeforeWrite: (p) => session.checkpoints?.captureFile(p),
            onOutput: (chunk) => observer.onToolOutput?.({ name, chunk }),
            mcp: session.mcp,
            sandbox: session.sandbox
          });
        } catch (err) {
          result = `ERROR: ${err.message}`;
          error = true;
        }
        const durationMs = Date.now() - t0;
        observer.onToolResult?.({ name, args, summary, result: String(result), error, durationMs });
        messages.push({
          role: "tool",
          tool_call_id: call.id,
          content: String(result).slice(0, MAX_TOOL_RESULT_CHARS)
        });
      }
    }
    if (autoSave) session.save();
    observer.onMaxRounds?.(MAX_TOOL_ROUNDS);
    return { converged: false, rounds: MAX_TOOL_ROUNDS };
  } catch (err) {
    rollbackFailedTurn(messages);
    throw err;
  } finally {
    session.checkpoints?.commitTurn();
  }
}

// src/domain/conversation/session.js
function validateSessionId(id) {
  const clean = String(id ?? "").trim();
  if (!clean || clean === "." || clean === ".." || !/^[a-zA-Z0-9._-]+$/.test(clean)) {
    throw new Error(`Invalid session id: ${id}`);
  }
  return clean;
}
function createSessionId() {
  const ts = (/* @__PURE__ */ new Date()).toISOString().replace(/[-:]/g, "").replace(/\..+$/, "").replace("T", "-");
  const rand = Math.random().toString(36).slice(2, 6);
  return `${ts}-${rand}`;
}
function summarizeSession(data, fallbackId = "?") {
  const msgs = Array.isArray(data?.messages) ? data.messages : [];
  const firstUser = msgs.find((m) => m.role === "user")?.content;
  const preview = typeof firstUser === "string" ? firstUser.replace(/\s+/g, " ").trim().slice(0, 60) : "";
  return {
    id: data?.id ?? fallbackId,
    cwd: data?.cwd ?? "?",
    model: data?.model ?? "?",
    updatedAt: data?.updatedAt ?? 0,
    turns: msgs.filter((m) => m.role === "user").length,
    preview
  };
}
function formatSessions(sessions) {
  if (!sessions.length) return "belum ada sesi tersimpan";
  return sessions.map((s, i) => {
    const when = s.updatedAt ? new Date(s.updatedAt).toISOString().slice(0, 16).replace("T", " ") : "?";
    const shortModel2 = String(s.model).split("/").pop();
    const head = `${String(i + 1).padStart(2)}. ${s.id} (${s.turns} turn \xB7 ${shortModel2} \xB7 ${when})`;
    return s.preview ? `${head}
    "${s.preview}" \u2014 ${s.cwd}` : `${head}
    ${s.cwd}`;
  }).join("\n");
}

// src/domain/conversation/usage.js
var MODEL_RATES = [
  ["-free", 0, 0],
  [":free", 0, 0],
  ["gpt-4o-mini", 0.15, 0.6],
  ["gpt-4o", 2.5, 10],
  ["gpt-4.1-mini", 0.4, 1.6],
  ["gpt-4.1-nano", 0.1, 0.4],
  ["gpt-4.1", 2, 8],
  ["claude-opus", 15, 75],
  ["claude-sonnet", 3, 15],
  ["claude-haiku", 0.8, 4],
  ["gemini-2.5-pro", 1.25, 10],
  ["gemini-2.5-flash", 0.15, 0.6],
  ["deepseek-reasoner", 0.55, 2.19],
  ["deepseek-chat", 0.27, 1.1],
  ["llama-3.3-70b", 0.59, 0.79]
];
function estimateTextTokens(text) {
  if (!text) return 0;
  return Math.ceil(String(text).length / 4);
}
function estimateMessagesTokens(messages) {
  let total = 0;
  for (const m of messages ?? []) {
    total += 4;
    if (m.content) total += estimateTextTokens(m.content);
    if (m.tool_calls?.length) total += estimateTextTokens(JSON.stringify(m.tool_calls));
  }
  return total;
}
function estimateCost(model, promptTokens, completionTokens) {
  const m = String(model ?? "").toLowerCase();
  for (const [pat, inp, out] of MODEL_RATES) {
    if (m.includes(pat)) {
      return (promptTokens * inp + completionTokens * out) / 1e6;
    }
  }
  return null;
}
function formatTokenCount(n) {
  if (n >= 1e6) return `${(n / 1e6).toFixed(2)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}k`;
  return String(Math.round(n));
}
function formatUsd(usd) {
  if (usd === 0) return "$0.00";
  if (usd < 1e-4) return "<$0.0001";
  if (usd < 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(3)}`;
}
var UsageTracker = class {
  constructor() {
    this.reset();
  }
  reset() {
    this.requests = 0;
    this.promptTokens = 0;
    this.completionTokens = 0;
    this.totalTokens = 0;
    this.costUsd = 0;
    this.hasCost = false;
    this.hasEstimated = false;
  }
  record(usage, model) {
    if (!usage) return;
    const p = Number(usage.promptTokens) || 0;
    const c = Number(usage.completionTokens) || 0;
    const t = Number(usage.totalTokens) || p + c;
    this.requests += 1;
    this.promptTokens += p;
    this.completionTokens += c;
    this.totalTokens += t;
    if (usage.estimated) this.hasEstimated = true;
    const cost = estimateCost(model, p, c);
    if (cost !== null) {
      this.costUsd += cost;
      this.hasCost = true;
    }
  }
  formatSummary(messages, model) {
    const ctxTokens = estimateMessagesTokens(messages);
    const estMark = this.hasEstimated ? " (estimasi)" : "";
    const costStr = this.hasCost ? formatUsd(this.costUsd) : this.requests === 0 ? "$0.00" : "tidak diketahui (model kustom)";
    return [
      `model        : ${model}`,
      `request      : ${this.requests}`,
      `token masuk  : ${formatTokenCount(this.promptTokens)} (${this.promptTokens})${estMark}`,
      `token keluar : ${formatTokenCount(this.completionTokens)} (${this.completionTokens})${estMark}`,
      `total token  : ${formatTokenCount(this.totalTokens)} (${this.totalTokens})${estMark}`,
      `konteks aktif: ~${formatTokenCount(ctxTokens)} tok (${messages.length} pesan)`,
      `estimasi $   : ${costStr}`
    ].join("\n");
  }
  formatFooter(messages) {
    const tok = this.totalTokens > 0 ? `${this.hasEstimated ? "~" : ""}${formatTokenCount(this.totalTokens)} tok` : `~${formatTokenCount(estimateMessagesTokens(messages))} ctx`;
    return this.hasCost ? `${tok} \xB7 ${formatUsd(this.costUsd)}` : tok;
  }
};

// src/application/slash-commands.js
function formatHelp(surface = "repl") {
  const common = [
    "/help             tampilkan bantuan ini",
    "/model [f|id]     daftar/pilih/ganti model",
    "/skills [nama]    daftar skill / tampilkan isi",
    "/mcp [reload]     status server MCP & daftar tool eksternal",
    "/sandbox [on|off] status/toggle sandbox run_bash",
    "/sessions         daftar sesi tersimpan",
    "/resume [no|id]   lanjutkan sesi sebelumnya",
    "/checkpoints      daftar checkpoint file yang bisa di-undo",
    "/undo [no]        kembalikan file & percakapan ke sebelum checkpoint",
    "/stats (/cost)    statistik token & estimasi biaya sesi",
    "/compact [fokus]  padatkan riwayat percakapan lama menjadi ringkasan",
    "/clear            reset riwayat percakapan (mulai sesi baru)",
    "/quit (/exit, /q) keluar (atau Ctrl+C / Ctrl+D)"
  ];
  if (surface === "tui") {
    return [
      ...common,
      "shift+tab         ganti mode auto/confirm",
      "esc               tutup notice",
      "ctrl+c / ctrl+d   keluar kapan saja"
    ].join("\n");
  }
  return [
    "perintah:",
    ...common.map((l) => `  ${l}`),
    "tools: read_file, write_file, edit_file, list_dir, glob, grep, run_bash, skill, web_fetch, web_search",
    "project context: AGENTS.md / CLAUDE.md / GEMINI.md di cwd dimuat otomatis",
    "skills: skills/<nama>/SKILL.md (proyek) atau ~/.config/agentcli/skills/ (global)"
  ].join("\n");
}
async function dispatchSlashCommand(session, rawInput, {
  surface = "repl",
  ensureMcpReady,
  onUsage
} = {}) {
  const text = String(rawInput ?? "").trim();
  if (!text.startsWith("/")) return { handled: false };
  if (text === "/exit" || text === "/quit" || text === "/q") {
    return { handled: true, action: "exit" };
  }
  if (text === "/help") {
    return { handled: true, action: "info", output: formatHelp(surface) };
  }
  if (text === "/model" || text.startsWith("/model ")) {
    return { handled: true, action: "model", arg: text.slice("/model".length).trim() };
  }
  if (text === "/skills" || text.startsWith("/skills ")) {
    const arg = text.slice("/skills".length).trim();
    const skills = session.ports.skills.discover(session.cwd);
    if (!arg) {
      if (!skills.length) {
        return {
          handled: true,
          action: "info",
          tone: "info",
          output: "belum ada skill \u2014 buat skills/<nama>/SKILL.md (proyek) atau ~/.config/agentcli/skills/<nama>/SKILL.md (global)"
        };
      }
      const listText = skills.map((s) => `${s.name} \u2014 ${s.description}
  ${s.source}`).join("\n\n") + "\n\nmuat isi penuh: /skills <nama>";
      return { handled: true, action: "info", output: listText, skills };
    }
    const body = session.ports.skills.load(session.cwd, arg);
    if (body) return { handled: true, action: "info", output: body.trim() };
    return {
      handled: true,
      action: "info",
      tone: "error",
      output: `skill "${arg}" tidak ditemukan (tersedia: ${skills.map((s) => s.name).join(", ") || "tidak ada"})`
    };
  }
  if (text === "/mcp" || text.startsWith("/mcp ")) {
    const arg = text.slice("/mcp".length).trim();
    await ensureMcpReady?.();
    if (arg === "reload") await session.mcp?.reload?.();
    const status = session.mcp?.formatStatus?.() ?? "MCP tidak aktif";
    return {
      handled: true,
      action: "info",
      tone: arg === "reload" ? "success" : "info",
      output: arg === "reload" ? `MCP dimuat ulang
${status}` : status
    };
  }
  if (text === "/sandbox" || text.startsWith("/sandbox ")) {
    const arg = text.slice("/sandbox".length).trim().toLowerCase();
    if (arg === "on" || arg === "1" || arg === "true") session.sandbox = true;
    else if (arg === "off" || arg === "0" || arg === "false") session.sandbox = false;
    else if (arg) {
      return {
        handled: true,
        action: "info",
        tone: "warn",
        output: `argumen tidak dikenal "${arg}" \u2014 gunakan: /sandbox on | /sandbox off`
      };
    }
    return {
      handled: true,
      action: "sandbox-changed",
      output: session.ports.formatSandboxStatus(session.sandbox)
    };
  }
  if (text === "/sessions") {
    return { handled: true, action: "info", output: formatSessions(session.listSessions()) };
  }
  if (text === "/resume" || text.startsWith("/resume ")) {
    const arg = text.slice("/resume".length).trim();
    if (!arg) {
      const sessions = session.listSessions();
      const body = formatSessions(sessions);
      return {
        handled: true,
        action: "resume-prompt",
        sessions,
        output: sessions.length ? `${body}

lanjutkan: /resume <nomor|id>` : body
      };
    }
    const res = session.resume(arg);
    if (!res.ok) return { handled: true, action: "info", tone: "error", output: res.reason };
    return {
      handled: true,
      action: "history-replaced",
      tone: "success",
      output: `sesi dimuat: ${res.id} (${res.turns} turn)`
    };
  }
  if (text === "/checkpoints") {
    return {
      handled: true,
      action: "info",
      output: session.checkpoints?.formatList(session.cwd) ?? "checkpoint tidak aktif"
    };
  }
  if (text === "/undo" || text.startsWith("/undo ")) {
    const ref = text.slice("/undo".length).trim() || null;
    const res = session.undo(ref);
    if (!res.ok) return { handled: true, action: "info", tone: "warn", output: res.reason };
    return {
      handled: true,
      action: "history-replaced",
      tone: "success",
      output: session.ports.formatUndoResult(res, session.cwd)
    };
  }
  if (text === "/stats" || text === "/cost") {
    return {
      handled: true,
      action: "info",
      output: session.usage.formatSummary(session.messages, session.client.model)
    };
  }
  if (text === "/compact" || text.startsWith("/compact ")) {
    const instruction = text.slice("/compact".length).trim();
    try {
      const res = await session.compact(instruction, onUsage);
      if (!res.compacted) return { handled: true, action: "info", output: res.reason };
      return {
        handled: true,
        action: "history-replaced",
        tone: "success",
        output: `konteks dipadatkan: ${res.beforeCount} \u2192 ${res.afterCount} pesan (~${formatTokenCount(res.beforeTokens)} \u2192 ~${formatTokenCount(res.afterTokens)} tok)`
      };
    } catch (err) {
      return { handled: true, action: "info", tone: "error", output: `gagal memadatkan: ${err.message}` };
    }
  }
  if (text === "/clear") {
    session.reset();
    return { handled: true, action: "cleared", output: "konteks di-reset" };
  }
  return { handled: false };
}

// src/infrastructure/llm/openai-client.js
var MAX_MODEL_LIST = 30;
async function fetchModels(client, filter) {
  const res = await fetch(`${client.baseURL}/models`, {
    headers: client.headers?.() ?? { "content-type": "application/json" }
  });
  if (!res.ok) {
    throw new Error(`GET /models ${res.status}: (provider mungkin tidak mendukung listing model)`);
  }
  const data = await res.json();
  const items = Array.isArray(data) ? data : data.data;
  if (!Array.isArray(items)) throw new Error("Unexpected /models response shape");
  let ids = items.map((m) => m.id).filter(Boolean);
  if (filter) {
    const f = filter.toLowerCase();
    ids = ids.filter((id) => id.toLowerCase().includes(f));
  }
  return [...new Set(ids)].sort().slice(0, MAX_MODEL_LIST);
}
function switchModel(client, model) {
  client.model = model;
}

// src/infrastructure/mcp/stdio-mcp-manager.js
import { readFileSync } from "node:fs";
import path2 from "node:path";
import { spawn } from "node:child_process";

// src/infrastructure/config/paths.js
import { existsSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
function configHome() {
  return process.env.AGENTCLI_HOME || os.homedir();
}
function configDir() {
  return path.join(configHome(), ".config", "agentcli");
}
function sessionsDir() {
  return path.join(configDir(), "sessions");
}
function checkpointsDir() {
  return path.join(configDir(), "checkpoints");
}
function packageRoot(fromUrl = import.meta.url) {
  let dir = path.dirname(fileURLToPath(fromUrl));
  for (let i = 0; i < 6; i++) {
    if (existsSync(path.join(dir, "package.json"))) return dir;
    const parent = path.dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  return dir;
}

// src/infrastructure/mcp/stdio-mcp-manager.js
var REQUEST_TIMEOUT_MS = 2e4;
function sanitizeName(s) {
  return String(s ?? "").replace(/[^a-zA-Z0-9_-]/g, "_");
}
function loadMcpConfig(cwd) {
  const candidates = [
    path2.join(configDir(), "mcp.json"),
    path2.join(cwd, ".agentcli", "mcp.json")
  ];
  const servers = {};
  const sources = [];
  for (const file of candidates) {
    let parsed;
    try {
      parsed = JSON.parse(readFileSync(file, "utf8"));
    } catch {
      continue;
    }
    const map = parsed?.mcpServers;
    if (!map || typeof map !== "object") continue;
    sources.push(file);
    for (const [name, cfg] of Object.entries(map)) {
      if (!cfg || typeof cfg.command !== "string" || !cfg.command.trim()) continue;
      servers[name] = {
        command: cfg.command,
        args: Array.isArray(cfg.args) ? cfg.args.map(String) : [],
        env: cfg.env && typeof cfg.env === "object" ? cfg.env : {},
        cwd: typeof cfg.cwd === "string" ? path2.resolve(path2.dirname(file), cfg.cwd) : cwd,
        source: file
      };
    }
  }
  return { servers, sources };
}
var McpServerClient = class {
  constructor(name, cfg) {
    this.name = name;
    this.cfg = cfg;
    this.proc = null;
    this.nextId = 1;
    this.pending = /* @__PURE__ */ new Map();
    this.buf = "";
    this.stderr = "";
    this.tools = [];
    this.closed = false;
  }
  async connect() {
    this.proc = spawn(this.cfg.command, this.cfg.args, {
      cwd: this.cfg.cwd,
      env: { ...process.env, ...this.cfg.env },
      stdio: ["pipe", "pipe", "pipe"]
    });
    this.proc.stdin.on("error", () => {
    });
    this.proc.stdout.setEncoding("utf8");
    this.proc.stdout.on("data", (chunk) => this.#onData(chunk));
    this.proc.stderr.setEncoding("utf8");
    this.proc.stderr.on("data", (chunk) => {
      if (this.stderr.length < 4e3) this.stderr += chunk;
    });
    const failAll = (err) => {
      for (const [, p] of this.pending) {
        clearTimeout(p.timer);
        p.reject(err);
      }
      this.pending.clear();
    };
    this.proc.on("error", (err) => failAll(err));
    this.proc.on("exit", (code, sig) => {
      if (!this.closed) {
        const detail = this.stderr.trim() ? `: ${this.stderr.trim().slice(0, 200)}` : "";
        failAll(new Error(`MCP server "${this.name}" exited (${code ?? sig})${detail}`));
      }
    });
    await this.request("initialize", {
      protocolVersion: "2024-11-05",
      capabilities: {},
      clientInfo: { name: "agentcli", version: "0.1.0" }
    });
    this.notify("notifications/initialized", {});
    const res = await this.request("tools/list", {});
    this.tools = Array.isArray(res?.tools) ? res.tools : [];
    return this.tools;
  }
  #onData(chunk) {
    this.buf += chunk;
    let nl;
    while ((nl = this.buf.indexOf("\n")) >= 0) {
      const line = this.buf.slice(0, nl).trim();
      this.buf = this.buf.slice(nl + 1);
      if (!line) continue;
      let msg;
      try {
        msg = JSON.parse(line);
      } catch {
        continue;
      }
      if (msg.id == null) continue;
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
  request(method, params, timeoutMs = REQUEST_TIMEOUT_MS) {
    if (!this.proc || this.closed) {
      return Promise.reject(new Error(`MCP server "${this.name}" is not connected`));
    }
    const id = this.nextId++;
    const line = JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n";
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
  notify(method, params) {
    if (!this.proc || this.closed) return;
    try {
      this.proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", method, params }) + "\n");
    } catch {
    }
  }
  async callTool(toolName, args) {
    const res = await this.request("tools/call", { name: toolName, arguments: args ?? {} });
    const parts = [];
    for (const block of res?.content ?? []) {
      if (block.type === "text" && block.text != null) parts.push(String(block.text));
      else if (block.type === "resource" && block.resource?.text != null) parts.push(String(block.resource.text));
      else parts.push(JSON.stringify(block));
    }
    const text = parts.join("\n") || (res ? JSON.stringify(res) : "(no output)");
    return res?.isError ? `ERROR: ${text}` : text;
  }
  close() {
    this.closed = true;
    for (const [, p] of this.pending) {
      clearTimeout(p.timer);
      p.reject(new Error("MCP client closed"));
    }
    this.pending.clear();
    if (this.proc) {
      try {
        this.proc.stdin.end();
      } catch {
      }
      try {
        this.proc.kill("SIGTERM");
      } catch {
      }
      this.proc = null;
    }
  }
};
var McpManager = class _McpManager {
  constructor(cwd) {
    this.cwd = cwd;
    this.clients = /* @__PURE__ */ new Map();
    this.toolMap = /* @__PURE__ */ new Map();
    this.serverStates = [];
    this.sources = [];
  }
  static async create(cwd) {
    const mgr = new _McpManager(cwd);
    await mgr.reload();
    return mgr;
  }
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
        this.serverStates.push({ name, status: "connected", tools: toolNames, source: cfg.source });
      } catch (err) {
        client.close();
        this.serverStates.push({ name, status: "error", error: err.message, tools: [], source: cfg.source });
      }
    }));
  }
  toolDefs() {
    const defs = [];
    for (const [qualified, entry] of this.toolMap) {
      const schema = entry.schema?.inputSchema;
      defs.push({
        type: "function",
        function: {
          name: qualified,
          description: `[MCP ${entry.serverName}] ${entry.schema?.description || entry.toolName}`,
          parameters: schema && typeof schema === "object" ? schema : { type: "object", properties: {} }
        }
      });
    }
    return defs;
  }
  isMcpTool(name) {
    return this.toolMap.has(name);
  }
  async callTool(name, args) {
    const entry = this.toolMap.get(name);
    if (!entry) return `ERROR: unknown MCP tool "${name}"`;
    return await entry.client.callTool(entry.toolName, args);
  }
  formatStatus() {
    if (!this.serverStates.length) {
      return [
        "belum ada server MCP terkonfigurasi",
        `tambahkan mcpServers di ${path2.join(configDir(), "mcp.json")} atau .agentcli/mcp.json`
      ].join("\n");
    }
    const lines = [];
    for (const s of this.serverStates) {
      if (s.status === "connected") {
        lines.push(`\u25CF ${s.name} (terhubung, ${s.tools.length} tool) \u2014 ${s.source}`);
        if (s.tools.length) lines.push(`  tools: ${s.tools.join(", ")}`);
      } else {
        lines.push(`\u2717 ${s.name} (gagal: ${s.error}) \u2014 ${s.source}`);
      }
    }
    lines.push("muat ulang: /mcp reload");
    return lines.join("\n");
  }
  closeAll() {
    for (const client of this.clients.values()) client.close();
    this.clients.clear();
    this.toolMap.clear();
    this.serverStates = [];
  }
};

// src/domain/skill/skill.js
function parseFrontmatter(text) {
  const m = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?/.exec(text);
  if (!m) return { meta: {}, body: text };
  const meta = {};
  for (const line of m[1].split(/\r?\n/)) {
    const i = line.indexOf(":");
    if (i < 0) continue;
    const k = line.slice(0, i).trim();
    if (!k) continue;
    meta[k] = line.slice(i + 1).trim().replace(/^["']|["']$/g, "");
  }
  return { meta, body: text.slice(m[0].length) };
}
function formatSkillCatalog(skills) {
  if (!skills?.length) return "";
  return skills.map((s) => `- ${s.name}: ${String(s.description ?? "").slice(0, 200)}`).join("\n");
}

// src/application/build-system-prompt.js
var SYSTEM = `You are a CLI coding agent working in the user's project directory.
Be terse and concrete. Use tools to read files, list directories, and run commands
instead of guessing. Prefer the smallest correct change. After edits, summarize what
you changed and why. Never invent file contents \u2014 read before editing.`;
function buildSystem(cwd, { loadProjectContext: loadProjectContext2, discoverSkills: discoverSkills2 } = {}) {
  let prompt = SYSTEM;
  const ctx = loadProjectContext2 ? loadProjectContext2(cwd) : "";
  if (ctx) {
    prompt += `

Project context (AGENTS.md/CLAUDE.md/GEMINI.md), follow it when relevant:
${ctx}`;
  }
  const skills = discoverSkills2 ? discoverSkills2(cwd) : [];
  const catalog = formatSkillCatalog(skills);
  if (catalog) {
    prompt += `

Available skills \u2014 load one with the skill tool before using it:
${catalog}`;
  }
  return prompt;
}

// src/domain/policy/security.js
var RISKY_COMMAND_RE = /\brm\s+-[rf]|mkfs|dd\s+if=|shutdown|reboot|:\(\)\{|chmod\s+-R\s+777\s+\/|git\s+push\s+--force|git\s+reset\s+--hard|git\s+clean\s+-[a-z]*f|\bsudo\b|curl[^|]*\|\s*(ba)?sh/;
var SECRET_ENV_RE = /(API_KEY|SECRET|TOKEN|PASSWORD|PASSWD|PRIVATE_KEY|CREDENTIAL|AUTH_KEY|SESSION_KEY|^AWS_|^GH_|^GITHUB_|^NPM_|^OPENAI_|^ANTHROPIC_|^GEMINI_|^GROQ_|^DEEPSEEK_|^OPENROUTER_)/i;
var SANDBOX_DENY_RE = /(^|[;&|\s])sudo\b|(~|\$HOME|\/Users\/[^/\s]+|\/home\/[^/\s]+)\/\.(ssh|aws|gnupg|netrc)\b|\/etc\/(shadow|sudoers)\b|\bid_(rsa|ed25519)\b/;
function isRiskyCommand(command) {
  return RISKY_COMMAND_RE.test(String(command ?? ""));
}
function checkSandboxPolicy(command) {
  if (SANDBOX_DENY_RE.test(String(command ?? ""))) {
    return "SANDBOX BLOCKED: access to sensitive credential paths or sudo is not allowed in sandbox mode";
  }
  return null;
}
function sanitizedEnv(baseEnv = {}) {
  const clean = {};
  for (const [k, v] of Object.entries(baseEnv)) {
    if (v === void 0) continue;
    if (SECRET_ENV_RE.test(k)) continue;
    clean[k] = v;
  }
  return clean;
}
function isPrivateHost(hostname) {
  const h = String(hostname ?? "").toLowerCase().replace(/^\[|\]$/g, "");
  if (!h) return true;
  if (h === "localhost" || h.endsWith(".localhost") || h.endsWith(".local") || h === "0.0.0.0") return true;
  if (h.includes(":")) {
    if (h === "::1" || h === "::" || h.startsWith("fe80:") || h.startsWith("fc") || h.startsWith("fd") || h.startsWith("::ffff:")) {
      return true;
    }
  }
  if (/^(0x[0-9a-f]+|\d+)$/i.test(h)) return true;
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(h);
  if (m) {
    const [a, b] = [Number(m[1]), Number(m[2])];
    if (a === 0 || a === 10 || a === 127) return true;
    if (a === 169 && b === 254) return true;
    if (a === 192 && b === 168) return true;
    if (a === 172 && b >= 16 && b <= 31) return true;
    if (a === 100 && b >= 64 && b <= 127) return true;
  }
  return false;
}
function validateUrl(rawUrl, { allowPrivate = false } = {}) {
  let u;
  try {
    u = new URL(String(rawUrl ?? "").trim());
  } catch {
    throw new Error(`Invalid URL: ${rawUrl}`);
  }
  if (u.protocol !== "http:" && u.protocol !== "https:") {
    throw new Error(`Unsupported URL protocol: ${u.protocol} (only http/https allowed)`);
  }
  if (!allowPrivate && isPrivateHost(u.hostname)) {
    throw new Error(`Blocked private/loopback host: ${u.hostname}`);
  }
  return u;
}

// src/application/tool-registry.js
var TOOL_DEFS = [
  {
    type: "function",
    function: {
      name: "read_file",
      description: "Read a text file. Returns its full content.",
      parameters: {
        type: "object",
        properties: { path: { type: "string", description: "Relative or absolute file path" } },
        required: ["path"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "write_file",
      description: "Create or overwrite a text file with content.",
      parameters: {
        type: "object",
        properties: {
          path: { type: "string" },
          content: { type: "string" }
        },
        required: ["path", "content"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "list_dir",
      description: "List files and folders in a directory.",
      parameters: {
        type: "object",
        properties: { path: { type: "string", description: 'Directory path, "." for cwd' } },
        required: ["path"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "run_bash",
      description: "Run a bash command and return stdout+stderr. Use for builds, tests, git, search. Dangerous commands may require user confirmation.",
      parameters: {
        type: "object",
        properties: { command: { type: "string" } },
        required: ["command"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "edit_file",
      description: "Replace an exact substring in a text file. old_string must match EXACTLY (including whitespace). If it occurs multiple times, either add surrounding context to make it unique or set replace_all=true.",
      parameters: {
        type: "object",
        properties: {
          path: { type: "string" },
          old_string: { type: "string", description: "Exact text to find" },
          new_string: { type: "string", description: "Replacement text" },
          replace_all: { type: "boolean", description: "Replace every occurrence (default false)" }
        },
        required: ["path", "old_string", "new_string"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "glob",
      description: 'Find files by glob pattern (e.g. "src/**/*.js", "*.md"). Skips node_modules and .git. Returns matching paths, max 200.',
      parameters: {
        type: "object",
        properties: {
          pattern: { type: "string", description: "Glob pattern, relative to path (default cwd)" },
          path: { type: "string", description: 'Base directory, "." for cwd' }
        },
        required: ["pattern"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "grep",
      description: 'Search file contents with a regular expression. Returns "path:line: text" matches, max 200. Use include to filter files by glob (e.g. "*.ts").',
      parameters: {
        type: "object",
        properties: {
          pattern: { type: "string", description: "Regular expression (JavaScript syntax)" },
          path: { type: "string", description: 'File or directory to search, "." for cwd' },
          include: { type: "string", description: 'Glob filter for file names, e.g. "*.js"' }
        },
        required: ["pattern"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "skill",
      description: 'Load the full instructions of a skill listed under "Available skills" in the system prompt. Call it once before starting work that matches a skill description.',
      parameters: {
        type: "object",
        properties: {
          name: { type: "string", description: "Skill name exactly as listed in the system prompt" }
        },
        required: ["name"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "web_fetch",
      description: "Fetch a public HTTP/HTTPS URL and return readable text (HTML stripped) or raw JSON/text. Max 20,000 chars.",
      parameters: {
        type: "object",
        properties: {
          url: { type: "string", description: "Public http:// or https:// URL" },
          max_chars: { type: "integer", description: "Optional max characters to return (default 20000)" }
        },
        required: ["url"]
      }
    }
  },
  {
    type: "function",
    function: {
      name: "web_search",
      description: "Search the web and return top results (title, URL, snippet). Use web_fetch afterward if you need the full content of a result.",
      parameters: {
        type: "object",
        properties: {
          query: { type: "string", description: "Search query" },
          max_results: { type: "integer", description: "Number of results (default 5, max 20)" }
        },
        required: ["query"]
      }
    }
  }
];
function createToolExecutor(adapters) {
  return async function executeTool2(name, args, {
    cwd,
    confirm,
    onBeforeWrite,
    onOutput,
    allowPrivateWeb = false,
    mcp = null,
    sandbox = false
  }) {
    switch (name) {
      case "read_file":
        return adapters.fs.readFile(args, { cwd });
      case "write_file":
        return await adapters.fs.writeFile(args, { cwd, confirm, onBeforeWrite });
      case "edit_file":
        return await adapters.fs.editFile(args, { cwd, confirm, onBeforeWrite });
      case "list_dir":
        return adapters.fs.listDir(args, { cwd });
      case "glob":
        return adapters.fs.glob(args, { cwd });
      case "grep":
        return adapters.fs.grep(args, { cwd });
      case "run_bash": {
        if (typeof args.command !== "string" || !args.command.trim()) {
          return "ERROR: command must be a non-empty string";
        }
        if (isRiskyCommand(args.command) && !await confirm(`Run risky command?
  $ ${args.command}`)) {
          return "CANCELLED by user";
        }
        return sandbox ? await adapters.shell.execSandboxed(args.command, { cwd, timeout: 6e4, maxBuffer: 1024 * 1024, onOutput }) : await adapters.shell.execDirect(args.command, { cwd, timeout: 6e4, maxBuffer: 1024 * 1024, onOutput });
      }
      case "skill": {
        const body = adapters.skills.load(cwd, args.name);
        if (body === null) {
          const names = adapters.skills.discover(cwd).map((s) => s.name);
          return names.length ? `ERROR: unknown skill "${args.name}". Available: ${names.join(", ")}` : "ERROR: no skills found. Create skills/<name>/SKILL.md or ~/.config/agentcli/skills/<name>/SKILL.md.";
        }
        return body.trim() || `(skill "${args.name}" is empty)`;
      }
      case "web_fetch":
        return await adapters.web.fetch(args.url, {
          maxChars: args.max_chars ?? 2e4,
          allowPrivate: allowPrivateWeb
        });
      case "web_search":
        return await adapters.web.search(args.query, {
          maxResults: args.max_results ?? 5,
          allowPrivate: allowPrivateWeb
        });
      default:
        if (mcp?.isMcpTool(name)) {
          return await mcp.callTool(name, args);
        }
        return `unknown tool: ${name}`;
    }
  };
}

// src/application/compact-history.js
async function compactMessages(client, messages, { instruction = "", keepTurns = 2, onUsage } = {}) {
  const userIndices = [];
  for (let i = 1; i < messages.length; i++) {
    if (messages[i].role === "user") userIndices.push(i);
  }
  if (userIndices.length <= keepTurns || messages.length <= 4) {
    return { compacted: false, reason: "riwayat masih pendek, belum perlu dipadatkan" };
  }
  const splitIdx = userIndices[userIndices.length - keepTurns];
  const head = messages[0];
  const oldMsgs = messages.slice(1, splitIdx);
  const tail = messages.slice(splitIdx);
  if (!oldMsgs.length) {
    return { compacted: false, reason: "tidak ada giliran lama untuk dipadatkan" };
  }
  const transcript = oldMsgs.map((m) => {
    if (m.role === "tool") return `[tool]: ${String(m.content ?? "").slice(0, 500)}`;
    const tools = m.tool_calls?.length ? ` [calls: ${m.tool_calls.map((t) => t.function?.name).join(", ")}]` : "";
    return `[${m.role}]${tools}: ${String(m.content ?? "").slice(0, 1500)}`;
  }).join("\n");
  const focus = instruction ? `
Special focus requested by user: ${instruction}` : "";
  const summaryPrompt = [
    {
      role: "system",
      content: "You summarize coding agent conversations concisely so work can continue seamlessly. Preserve: key goals, decisions, modified file paths, errors found, and pending tasks. Use terse bullet points. Never invent details."
    },
    {
      role: "user",
      content: `Summarize this earlier conversation:${focus}

${transcript}`
    }
  ];
  const beforeCount = messages.length;
  const beforeTokens = estimateMessagesTokens(messages);
  const msg = await client.chat(summaryPrompt, void 0, { onUsage });
  const summary = String(msg?.content ?? "").trim();
  if (!summary) {
    return { compacted: false, reason: "model mengembalikan ringkasan kosong" };
  }
  const compactedArr = [
    head,
    { role: "user", content: `[Ringkasan percakapan sebelumnya]
${summary}` },
    { role: "assistant", content: "Dipahami. Konteks sebelumnya sudah diringkas, saya lanjutkan." },
    ...tail
  ];
  messages.splice(0, messages.length, ...compactedArr);
  return {
    compacted: true,
    beforeCount,
    afterCount: messages.length,
    beforeTokens,
    afterTokens: estimateMessagesTokens(messages),
    summary
  };
}

// src/application/agent-session.js
var AgentSession = class {
  /**
   * @param {object} opts
   * @param {object} opts.client
   * @param {string} opts.cwd
   * @param {boolean} [opts.sandbox=false]
   * @param {object} opts.ports
   * @param {object} opts.ports.sessions       - SessionRepositoryPort
   * @param {(sid: string) => object} opts.ports.createCheckpoints
   * @param {object} opts.ports.skills         - { discover(cwd), load(cwd, name) }
   * @param {(cwd: string) => string} opts.ports.loadProjectContext
   * @param {Function} opts.ports.executeTool
   * @param {(enabled: boolean) => string} opts.ports.formatSandboxStatus
   * @param {(res: object, cwd: string) => string} opts.ports.formatUndoResult
   * @param {object|null} [opts.mcp=null]
   */
  constructor({ client, cwd, sandbox = false, ports, mcp = null }) {
    this.client = client;
    this.cwd = cwd;
    this.ports = ports;
    this.sandbox = Boolean(sandbox);
    this.mcp = mcp;
    this.id = createSessionId();
    this.usage = new UsageTracker();
    this.checkpoints = ports.createCheckpoints ? ports.createCheckpoints(this.id) : null;
    this.messages = [{ role: "system", content: this.buildSystemPrompt() }];
  }
  buildSystemPrompt() {
    return buildSystem(this.cwd, {
      loadProjectContext: this.ports.loadProjectContext,
      discoverSkills: this.ports.skills?.discover
    });
  }
  allTools() {
    return [...TOOL_DEFS, ...this.mcp?.toolDefs() ?? []];
  }
  recordUsage(u) {
    this.usage.record(u, this.client.model);
  }
  /** Simpan sesi bila sudah ada minimal 1 giliran user (atau paksa saat overwrite pasca-undo). */
  save({ force = false } = {}) {
    if (!this.ports.sessions) return;
    if (!force && !this.messages.some((m) => m.role === "user")) return;
    try {
      this.ports.sessions.save({
        id: this.id,
        cwd: this.cwd,
        model: this.client.model,
        messages: this.messages
      });
    } catch {
    }
  }
  listSessions(opts) {
    return this.ports.sessions ? this.ports.sessions.list(opts) : [];
  }
  /** Reset konteks + mulai sesi baru (sesi lama tetap aman di disk). */
  reset() {
    this.messages.splice(0, this.messages.length, { role: "system", content: this.buildSystemPrompt() });
    this.id = createSessionId();
    this.checkpoints?.reset(this.id);
    this.usage.reset();
  }
  /** Muat ulang sesi berdasarkan nomor urut, ID penuh, prefix unik, atau `true` (terbaru). */
  resume(ref) {
    const key = ref === true ? "1" : String(ref ?? "").trim();
    const loaded = this.ports.sessions ? this.ports.sessions.load(key) : null;
    if (!loaded) {
      return { ok: false, ref: key, reason: `sesi "${key}" tidak ditemukan` };
    }
    const restored = Array.isArray(loaded.messages) ? [...loaded.messages] : [];
    if (restored[0]?.role !== "system") {
      restored.unshift({ role: "system", content: this.buildSystemPrompt() });
    }
    this.messages.splice(0, this.messages.length, ...restored);
    this.id = loaded.id;
    this.checkpoints?.reset(this.id);
    this.usage.reset();
    return { ok: true, id: this.id, turns: countUserTurns(this.messages) };
  }
  /** Kembalikan file & percakapan ke sebelum checkpoint. */
  undo(ref = null) {
    if (!this.checkpoints) return { ok: false, reason: "checkpoint tidak aktif" };
    const res = this.checkpoints.undo(ref, this.messages);
    if (res.ok) this.save({ force: true });
    return res;
  }
  /** Padatkan riwayat percakapan lama lewat LLM. */
  async compact(instruction = "", onUsage) {
    const res = await compactMessages(this.client, this.messages, {
      instruction,
      onUsage: (u) => {
        this.recordUsage(u);
        onUsage?.(u);
      }
    });
    if (res.compacted) this.save();
    return res;
  }
  close() {
    this.mcp?.closeAll?.();
  }
};

// src/infrastructure/persistence/file-session-repo.js
import { mkdirSync, readdirSync, readFileSync as readFileSync2, writeFileSync, unlinkSync } from "node:fs";
import path3 from "node:path";
var MAX_SESSIONS = 50;
function pruneSessions() {
  try {
    const dir = sessionsDir();
    const files = readdirSync(dir).filter((f) => f.endsWith(".json")).map((f) => {
      const p = path3.join(dir, f);
      try {
        return { file: p, updatedAt: JSON.parse(readFileSync2(p, "utf8")).updatedAt ?? 0 };
      } catch {
        return { file: p, updatedAt: 0 };
      }
    }).sort((a, b) => b.updatedAt - a.updatedAt);
    for (const old of files.slice(MAX_SESSIONS)) {
      try {
        unlinkSync(old.file);
      } catch {
      }
    }
  } catch {
  }
}
function readSession(id) {
  try {
    const safeId = validateSessionId(id);
    return JSON.parse(readFileSync2(path3.join(sessionsDir(), `${safeId}.json`), "utf8"));
  } catch {
    return null;
  }
}
function saveSession({ id, cwd, model, messages }) {
  const safeId = validateSessionId(id);
  const dir = sessionsDir();
  mkdirSync(dir, { recursive: true });
  const payload = {
    id: safeId,
    cwd,
    model,
    updatedAt: Date.now(),
    messages
  };
  writeFileSync(path3.join(dir, `${safeId}.json`), JSON.stringify(payload));
  pruneSessions();
  return safeId;
}
function listSessions({ cwd, limit = 20 } = {}) {
  const dir = sessionsDir();
  let files;
  try {
    files = readdirSync(dir).filter((f) => f.endsWith(".json"));
  } catch {
    return [];
  }
  const out = [];
  for (const f of files) {
    try {
      const data = JSON.parse(readFileSync2(path3.join(dir, f), "utf8"));
      if (cwd && data.cwd !== cwd) continue;
      out.push(summarizeSession(data, f.replace(/\.json$/, "")));
    } catch {
    }
  }
  out.sort((a, b) => b.updatedAt - a.updatedAt);
  return out.slice(0, limit);
}
function loadSession(ref) {
  let key = String(ref ?? "").trim();
  if (!key) return null;
  if (key === "latest" || key === "last") key = "1";
  const all = listSessions({ limit: MAX_SESSIONS });
  const byNumber = Number.parseInt(key, 10);
  if (Number.isInteger(byNumber) && String(byNumber) === key && byNumber >= 1 && byNumber <= all.length) {
    return readSession(all[byNumber - 1].id);
  }
  const exact = all.find((s) => s.id === key);
  if (exact) return readSession(exact.id);
  const prefixed = all.filter((s) => s.id.startsWith(key));
  return prefixed.length === 1 ? readSession(prefixed[0].id) : null;
}
var fileSessionRepository = {
  save: saveSession,
  list: listSessions,
  load: loadSession
};

// src/infrastructure/persistence/file-checkpoint-repo.js
import { mkdirSync as mkdirSync2, readFileSync as readFileSync3, writeFileSync as writeFileSync2, statSync, unlinkSync as unlinkSync2, existsSync as existsSync2 } from "node:fs";
import path4 from "node:path";
var MAX_CHECKPOINTS = 30;
var MAX_SNAPSHOT_BYTES = 512 * 1024;
var CheckpointStore = class {
  constructor(sessionId) {
    this.items = [];
    this.draft = null;
    this.sessionId = null;
    this.reset(sessionId);
  }
  reset(sessionId) {
    this.sessionId = validateSessionId(sessionId);
    this.draft = null;
    this.items = this.#load();
  }
  #filePath() {
    return path4.join(checkpointsDir(), `${this.sessionId}.json`);
  }
  #load() {
    try {
      const data = JSON.parse(readFileSync3(this.#filePath(), "utf8"));
      return Array.isArray(data) ? data : [];
    } catch {
      return [];
    }
  }
  #save() {
    try {
      mkdirSync2(checkpointsDir(), { recursive: true });
      writeFileSync2(this.#filePath(), JSON.stringify(this.items));
    } catch {
    }
  }
  beginTurn(label, convoLength) {
    this.draft = {
      id: Date.now(),
      createdAt: Date.now(),
      label: String(label ?? "").replace(/\s+/g, " ").trim().slice(0, 60),
      convoLength,
      files: {}
    };
  }
  captureFile(absPath) {
    if (!this.draft) return;
    const p = path4.resolve(absPath);
    if (Object.prototype.hasOwnProperty.call(this.draft.files, p)) return;
    try {
      const st = statSync(p);
      if (st.size > MAX_SNAPSHOT_BYTES) {
        this.draft.files[p] = { existed: true, skipped: true, content: null };
      } else {
        this.draft.files[p] = { existed: true, skipped: false, content: readFileSync3(p, "utf8") };
      }
    } catch {
      this.draft.files[p] = { existed: false, skipped: false, content: null };
    }
  }
  commitTurn() {
    const d = this.draft;
    this.draft = null;
    if (!d || !Object.keys(d.files).length) return null;
    this.items.push(d);
    if (this.items.length > MAX_CHECKPOINTS) {
      this.items.splice(0, this.items.length - MAX_CHECKPOINTS);
    }
    this.#save();
    return d;
  }
  list() {
    return this.items;
  }
  undo(ref = null, messages = null) {
    if (!this.items.length) {
      return { ok: false, reason: "belum ada checkpoint untuk di-undo" };
    }
    let targetIdx = this.items.length - 1;
    if (ref !== null && ref !== void 0 && String(ref).trim() !== "") {
      const n = Number.parseInt(String(ref).trim(), 10);
      if (!Number.isInteger(n) || String(n) !== String(ref).trim() || n < 1 || n > this.items.length) {
        return { ok: false, reason: `checkpoint "${ref}" tidak valid (tersedia: 1..${this.items.length})` };
      }
      targetIdx = n - 1;
    }
    const toUndo = this.items.slice(targetIdx);
    const restored = /* @__PURE__ */ new Set();
    const deleted = /* @__PURE__ */ new Set();
    const skipped = /* @__PURE__ */ new Set();
    for (let i = toUndo.length - 1; i >= 0; i--) {
      const cp = toUndo[i];
      for (const [filePath, snap] of Object.entries(cp.files)) {
        if (snap.skipped) {
          skipped.add(filePath);
          continue;
        }
        if (snap.existed) {
          mkdirSync2(path4.dirname(filePath), { recursive: true });
          writeFileSync2(filePath, snap.content);
          deleted.delete(filePath);
          restored.add(filePath);
        } else {
          if (existsSync2(filePath)) {
            try {
              unlinkSync2(filePath);
            } catch {
            }
          }
          restored.delete(filePath);
          deleted.add(filePath);
        }
      }
    }
    const target = this.items[targetIdx];
    this.items.splice(targetIdx);
    this.#save();
    if (Array.isArray(messages) && typeof target.convoLength === "number" && target.convoLength >= 1 && target.convoLength <= messages.length) {
      messages.splice(target.convoLength);
    }
    return {
      ok: true,
      undoneCount: toUndo.length,
      label: target.label,
      restored: [...restored],
      deleted: [...deleted],
      skipped: [...skipped]
    };
  }
  formatList(cwd) {
    if (!this.items.length) return "belum ada checkpoint pada sesi ini";
    return this.items.map((cp, i) => {
      const when = new Date(cp.createdAt).toISOString().slice(0, 16).replace("T", " ");
      const files = Object.keys(cp.files).map((f) => path4.relative(cwd, f) || f);
      return `${String(i + 1).padStart(2)}. [${when}] "${cp.label}" (${files.length} file: ${files.join(", ")})`;
    }).join("\n");
  }
};
function formatUndoResult(res, cwd) {
  if (!res.ok) return res.reason;
  const rel = (p) => path4.relative(cwd, p) || p;
  const lines = [`undo berhasil (${res.undoneCount} checkpoint dikembalikan \u2014 "${res.label}")`];
  for (const f of res.restored) lines.push(`  dipulihkan: ${rel(f)}`);
  for (const f of res.deleted) lines.push(`  dihapus   : ${rel(f)}`);
  for (const f of res.skipped) lines.push(`  dilewati  : ${rel(f)} (>512KB)`);
  return lines.join("\n");
}

// src/infrastructure/skills/file-skill-repo.js
import { readdirSync as readdirSync2, readFileSync as readFileSync4 } from "node:fs";
import path5 from "node:path";
var BUNDLED_SKILLS = path5.join(packageRoot(import.meta.url), "skills");
function discoverSkills(cwd) {
  const roots = [
    path5.join(cwd, "skills"),
    path5.join(cwd, ".agentcli", "skills"),
    path5.join(configDir(), "skills"),
    BUNDLED_SKILLS
  ];
  const seen = /* @__PURE__ */ new Set();
  const skills = [];
  for (const root of roots) {
    let entries;
    try {
      entries = readdirSync2(root, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const e of entries) {
      if (!e.isDirectory()) continue;
      const file = path5.join(root, e.name, "SKILL.md");
      let text;
      try {
        text = readFileSync4(file, "utf8");
      } catch {
        continue;
      }
      const { meta, body } = parseFrontmatter(text);
      const name = meta.name || e.name;
      if (seen.has(name)) continue;
      seen.add(name);
      skills.push({
        name,
        description: meta.description || "(tanpa deskripsi)",
        body,
        source: path5.dirname(file)
      });
    }
  }
  return skills;
}
function loadSkill(cwd, name) {
  return discoverSkills(cwd).find((s) => s.name === name)?.body ?? null;
}

// src/infrastructure/skills/project-context.js
import { readFileSync as readFileSync5, statSync as statSync2 } from "node:fs";
import path6 from "node:path";
var MAX_CONTEXT_BYTES = 12 * 1024;
var CONTEXT_FILES = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
function loadProjectContext(cwd) {
  for (const name of CONTEXT_FILES) {
    const p = path6.join(cwd, name);
    try {
      if (statSync2(p).size > MAX_CONTEXT_BYTES) {
        return readFileSync5(p, "utf8").slice(0, MAX_CONTEXT_BYTES) + "\n[... truncated]";
      }
      return readFileSync5(p, "utf8");
    } catch {
    }
  }
  return "";
}

// src/infrastructure/tools/fs-tools.js
import { mkdirSync as mkdirSync3, readFileSync as readFileSync6, writeFileSync as writeFileSync3, statSync as statSync3, readdirSync as readdirSync3 } from "node:fs";
import path7 from "node:path";

// src/domain/policy/diff.js
function diffText(oldText, newText, maxLines = 40) {
  const a = oldText.split("\n");
  const b = newText.split("\n");
  if (a.length > 1500 || b.length > 1500) return null;
  const n = a.length, m = b.length;
  const dp = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
  for (let i2 = n - 1; i2 >= 0; i2--)
    for (let j2 = m - 1; j2 >= 0; j2--)
      dp[i2][j2] = a[i2] === b[j2] ? dp[i2 + 1][j2 + 1] + 1 : Math.max(dp[i2 + 1][j2], dp[i2][j2 + 1]);
  const ops = [];
  let i = 0, j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      ops.push(`- ${a[i++]}`);
    } else {
      ops.push(`+ ${b[j++]}`);
    }
  }
  while (i < n) ops.push(`- ${a[i++]}`);
  while (j < m) ops.push(`+ ${b[j++]}`);
  if (!ops.length) return "(no changes)";
  const shown = ops.slice(0, maxLines);
  return shown.join("\n") + (ops.length > shown.length ? `
... (${ops.length - shown.length} more changed lines)` : "");
}

// src/domain/policy/glob.js
function globToRegex(glob) {
  const segs = glob.split("/");
  let re = "";
  for (let i = 0; i < segs.length; i++) {
    const seg = segs[i];
    const last = i === segs.length - 1;
    if (seg === "**") {
      re += last ? ".*" : "(?:[^/]+/)*";
    } else {
      for (const c of seg) {
        if (c === "*") re += "[^/]*";
        else if (c === "?") re += "[^/]";
        else re += c.replace(/[.+^${}()|[\]\\]/g, "\\$&");
      }
      if (!last) re += "/";
    }
  }
  return new RegExp(`^${re}$`);
}

// src/infrastructure/tools/fs-tools.js
var SKIP_DIRS = /* @__PURE__ */ new Set(["node_modules", ".git"]);
function walkFiles(root, maxFiles = 5e3) {
  const out = [];
  const visit = (dir, rel) => {
    if (out.length >= maxFiles) return;
    let entries;
    try {
      entries = readdirSync3(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const e of entries) {
      if (out.length >= maxFiles) return;
      const child = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) {
        if (!SKIP_DIRS.has(e.name) && !e.name.startsWith(".")) visit(path7.join(dir, e.name), child);
      } else if (e.isFile()) {
        out.push(child);
      }
    }
  };
  visit(root, "");
  return out;
}
function readFileTool(args, { cwd }) {
  if (typeof args.path !== "string" || !args.path.trim()) return "ERROR: path is required";
  const p = path7.resolve(cwd, args.path);
  const stat = statSync3(p);
  if (stat.isDirectory()) return `ERROR: "${args.path}" is a directory, use list_dir instead`;
  if (stat.size > 256 * 1024) return `[file too large: ${stat.size} bytes]`;
  return readFileSync6(p, "utf8");
}
async function writeFileTool(args, { cwd, confirm, onBeforeWrite }) {
  if (typeof args.path !== "string" || !args.path.trim()) return "ERROR: path is required";
  if (typeof args.content !== "string") return "ERROR: content must be a string";
  const p = path7.resolve(cwd, args.path);
  let old = null;
  try {
    old = readFileSync6(p, "utf8");
  } catch {
  }
  if (old !== null && old === args.content) return `unchanged ${args.path} (content identical)`;
  if (old !== null) {
    const diff = diffText(old, args.content) ?? `(${old.split("\n").length} \u2192 ${args.content.split("\n").length} lines, too large for diff preview)`;
    if (!await confirm(`Overwrite ${args.path}?
${diff}`)) return "CANCELLED by user";
  }
  onBeforeWrite?.(p);
  mkdirSync3(path7.dirname(p), { recursive: true });
  writeFileSync3(p, args.content);
  return `wrote ${args.path} (${args.content.length} bytes)`;
}
async function editFileTool(args, { cwd, confirm, onBeforeWrite }) {
  if (typeof args.path !== "string" || !args.path.trim()) return "ERROR: path is required";
  if (typeof args.old_string !== "string" || !args.old_string) return "ERROR: old_string must be a non-empty string";
  if (typeof args.new_string !== "string") return "ERROR: new_string must be a string";
  const p = path7.resolve(cwd, args.path);
  const src = readFileSync6(p, "utf8");
  const count = src.split(args.old_string).length - 1;
  if (count === 0) {
    return `ERROR: old_string not found in ${args.path}. Read the file again and copy the text exactly, including whitespace.`;
  }
  if (count > 1 && !args.replace_all) {
    return `ERROR: old_string occurs ${count} times in ${args.path}. Add surrounding context to make it unique, or set replace_all=true.`;
  }
  const next = args.replace_all && count > 1 ? src.replaceAll(args.old_string, () => args.new_string) : src.replace(args.old_string, () => args.new_string);
  const diff = diffText(src, next) ?? `(${src.split("\n").length} \u2192 ${next.split("\n").length} lines, too large for diff preview)`;
  if (!await confirm(`Edit ${args.path}?
${diff}`)) return "CANCELLED by user";
  onBeforeWrite?.(p);
  writeFileSync3(p, next);
  return `edited ${args.path} (${count} occurrence${count > 1 ? "s" : ""} replaced)`;
}
function listDirTool(args, { cwd }) {
  const p = path7.resolve(cwd, args.path || ".");
  const entries = readdirSync3(p, { withFileTypes: true });
  return entries.slice(0, 200).map((e) => `${e.isDirectory() ? "d" : "-"} ${e.name}`).join("\n") || "(empty)";
}
function globTool(args, { cwd }) {
  if (typeof args.pattern !== "string" || !args.pattern.trim()) return "ERROR: pattern is required";
  const base = path7.resolve(cwd, args.path ?? ".");
  const pat = args.pattern.replace(/^\.\//, "");
  const re = globToRegex(pat);
  const hits = walkFiles(base).filter((f) => re.test(f));
  if (!hits.length) return "(no matches)";
  const shown = hits.slice(0, 200);
  return shown.join("\n") + (hits.length > shown.length ? `
(...${hits.length - shown.length} more)` : "");
}
function grepTool(args, { cwd }) {
  if (typeof args.pattern !== "string" || !args.pattern) return "ERROR: pattern is required";
  const target = path7.resolve(cwd, args.path ?? ".");
  const re = new RegExp(args.pattern);
  const stat = statSync3(target);
  const isSingleFile = stat.isFile();
  const files = isSingleFile ? [path7.relative(cwd, target) || path7.basename(target)] : walkFiles(target);
  const nameRe = args.include ? globToRegex(args.include) : null;
  const lines = [];
  for (const f of files) {
    if (nameRe && !nameRe.test(path7.basename(f))) continue;
    let content;
    try {
      content = readFileSync6(isSingleFile ? target : path7.resolve(target, f), "utf8");
    } catch {
      continue;
    }
    const arr = content.split("\n");
    for (let i = 0; i < arr.length && lines.length < 200; i++) {
      if (re.test(arr[i])) lines.push(`${f}:${i + 1}: ${arr[i].slice(0, 200)}`);
    }
    if (lines.length >= 200) break;
  }
  return lines.join("\n") || "(no matches)";
}

// src/domain/policy/html.js
var NAMED_ENTITIES = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  nbsp: " "
};
function decodeHtmlEntities(s) {
  return String(s ?? "").replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (m, code) => {
    const lc = code.toLowerCase();
    if (lc in NAMED_ENTITIES) return NAMED_ENTITIES[lc];
    if (lc.startsWith("#x")) {
      const cp = Number.parseInt(lc.slice(2), 16);
      return Number.isFinite(cp) ? String.fromCodePoint(cp) : m;
    }
    if (lc.startsWith("#")) {
      const cp = Number.parseInt(lc.slice(1), 10);
      return Number.isFinite(cp) ? String.fromCodePoint(cp) : m;
    }
    return m;
  });
}
function htmlToText(html) {
  const src = String(html ?? "");
  const titleMatch = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(src);
  const title = titleMatch ? decodeHtmlEntities(titleMatch[1].replace(/\s+/g, " ").trim()) : "";
  const stripped = src.replace(/<!--[\s\S]*?-->/g, " ").replace(/<(script|style|noscript|svg|head)\b[^>]*>[\s\S]*?<\/\1>/gi, "\n").replace(/<(br|hr)\s*\/?>/gi, "\n").replace(/<\/(p|div|section|article|header|footer|nav|main|h[1-6]|li|tr|blockquote|pre)>/gi, "\n").replace(/<li\b[^>]*>/gi, "- ").replace(/<[^>]+>/g, " ");
  const text = decodeHtmlEntities(stripped).replace(/[ \t\f\v]+/g, " ").replace(/ *\n */g, "\n").replace(/\n{3,}/g, "\n\n").trim();
  return { title, text };
}
function parseDuckDuckGoHtml(html, maxResults = 5) {
  const results = [];
  const linkRe = /<a\b[^>]*class="[^"]*result__a[^"]*"[^>]*href="([^"]+)"[^>]*>([\s\S]*?)<\/a>/gi;
  const snippetRe = /<(?:a|div)\b[^>]*class="[^"]*result__snippet[^"]*"[^>]*>([\s\S]*?)<\/(?:a|div)>/gi;
  const links = [];
  let m;
  while ((m = linkRe.exec(html)) !== null) {
    let href = decodeHtmlEntities(m[1]);
    try {
      const parsed = new URL(href, "https://html.duckduckgo.com");
      const uddg = parsed.searchParams.get("uddg");
      if (uddg) href = uddg;
    } catch {
    }
    const title = decodeHtmlEntities(m[2].replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim());
    if (title && href) links.push({ title, url: href, pos: m.index });
  }
  const snippets = [];
  while ((m = snippetRe.exec(html)) !== null) {
    const snippet = decodeHtmlEntities(m[1].replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim());
    snippets.push({ snippet, pos: m.index });
  }
  for (let i = 0; i < links.length && results.length < maxResults; i++) {
    const nextPos = links[i + 1]?.pos ?? Number.POSITIVE_INFINITY;
    const matchSnip = snippets.find((s) => s.pos > links[i].pos && s.pos < nextPos);
    results.push({
      title: links[i].title,
      url: links[i].url,
      snippet: matchSnip?.snippet ?? ""
    });
  }
  return results;
}

// src/infrastructure/tools/web-client.js
var USER_AGENT = "agentcli/0.1 (+https://github.com/agentcli)";
var MAX_REDIRECTS = 5;
var MAX_RAW_BYTES = 2 * 1024 * 1024;
async function readTextLimited(res, maxBytes = MAX_RAW_BYTES) {
  if (!res.body) return "";
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let out = "";
  let seen = 0;
  try {
    for (; ; ) {
      const { value, done } = await reader.read();
      if (done) break;
      seen += value.byteLength;
      if (seen > maxBytes) {
        const keep = value.byteLength - (seen - maxBytes);
        if (keep > 0) out += decoder.decode(value.subarray(0, keep), { stream: true });
        await reader.cancel().catch(() => {
        });
        break;
      }
      out += decoder.decode(value, { stream: true });
    }
    out += decoder.decode();
    return out;
  } finally {
    reader.releaseLock();
  }
}
async function safeFetch(rawUrl, { timeoutMs = 15e3, allowPrivate = false, headers = {} } = {}) {
  let current = validateUrl(rawUrl, { allowPrivate });
  for (let hop = 0; hop <= MAX_REDIRECTS; hop++) {
    const res = await fetch(current.href, {
      redirect: "manual",
      headers: { "user-agent": USER_AGENT, ...headers },
      signal: AbortSignal.timeout(timeoutMs)
    });
    if (res.status >= 300 && res.status < 400) {
      const loc = res.headers.get("location");
      if (!loc) return { res, finalUrl: current.href };
      await res.body?.cancel?.().catch(() => {
      });
      current = validateUrl(new URL(loc, current).href, { allowPrivate });
      continue;
    }
    return { res, finalUrl: current.href };
  }
  throw new Error(`Too many redirects (>${MAX_REDIRECTS})`);
}
async function webFetch(url, { maxChars = 2e4, timeoutMs = 15e3, allowPrivate = false } = {}) {
  const { res, finalUrl } = await safeFetch(url, {
    timeoutMs,
    allowPrivate,
    headers: { accept: "text/html, text/plain, application/json, application/xml;q=0.9, */*;q=0.1" }
  });
  if (!res.ok) {
    await res.body?.cancel?.().catch(() => {
    });
    return `ERROR: HTTP ${res.status} ${res.statusText} (${finalUrl})`;
  }
  const ct = (res.headers.get("content-type") ?? "").toLowerCase();
  const isText = !ct || ct.startsWith("text/") || ct.includes("json") || ct.includes("xml") || ct.includes("javascript");
  if (!isText) {
    await res.body?.cancel?.().catch(() => {
    });
    return `ERROR: Unsupported binary content-type "${ct}" at ${finalUrl}`;
  }
  const raw = await readTextLimited(res);
  let title = "";
  let body = raw;
  if (ct.includes("html") || /^\s*<!doctype\s+html/i.test(raw) || /^\s*<html\b/i.test(raw)) {
    ({ title, text: body } = htmlToText(raw));
  }
  const clipped = body.length > maxChars ? body.slice(0, maxChars) + `
[... truncated, ${body.length} total chars]` : body;
  const header = title ? `URL: ${finalUrl}
Title: ${title}

` : `URL: ${finalUrl}

`;
  return header + (clipped || "(empty body)");
}
async function webSearch(query, {
  maxResults = 5,
  timeoutMs = 15e3,
  searchURL = process.env.AGENTCLI_SEARCH_URL,
  allowPrivate = false
} = {}) {
  const q = String(query ?? "").trim();
  if (!q) return "ERROR: query must not be empty";
  const cap = Math.max(1, Math.min(20, Number(maxResults) || 5));
  let target;
  if (searchURL) {
    target = searchURL.includes("{query}") ? searchURL.replace("{query}", encodeURIComponent(q)) : `${searchURL}${searchURL.includes("?") ? "&" : "?"}q=${encodeURIComponent(q)}`;
  } else {
    target = `https://html.duckduckgo.com/html/?q=${encodeURIComponent(q)}`;
  }
  const { res } = await safeFetch(target, {
    timeoutMs,
    allowPrivate: allowPrivate || Boolean(searchURL && process.env.AGENTCLI_SEARCH_URL),
    headers: { accept: "application/json, text/html;q=0.9" }
  });
  if (!res.ok) return `ERROR: search HTTP ${res.status} ${res.statusText}`;
  const ct = (res.headers.get("content-type") ?? "").toLowerCase();
  const body = await res.text();
  let items = [];
  if (ct.includes("json") || body.trim().startsWith("{") || body.trim().startsWith("[")) {
    try {
      const data = JSON.parse(body);
      const arr = Array.isArray(data) ? data : data.results ?? data.items ?? [];
      items = arr.slice(0, cap).map((r) => ({
        title: String(r.title ?? r.name ?? "(tanpa judul)").trim(),
        url: String(r.url ?? r.link ?? "").trim(),
        snippet: String(r.content ?? r.snippet ?? r.description ?? "").trim()
      })).filter((r) => r.url);
    } catch {
      items = parseDuckDuckGoHtml(body, cap);
    }
  } else {
    items = parseDuckDuckGoHtml(body, cap);
  }
  if (!items.length) return `(no search results for "${q}")`;
  return items.map((r, i) => {
    const lines = [`${i + 1}. ${r.title}`, `   ${r.url}`];
    if (r.snippet) lines.push(`   ${r.snippet}`);
    return lines.join("\n");
  }).join("\n\n");
}

// src/infrastructure/tools/os-sandbox.js
import { execSync, execFileSync, spawn as spawn2, spawnSync } from "node:child_process";
import { existsSync as existsSync3, mkdirSync as mkdirSync4, realpathSync } from "node:fs";
import os2 from "node:os";
import path8 from "node:path";
var cachedBackend = null;
function detectSandboxBackend() {
  if (cachedBackend) return cachedBackend;
  if (process.platform === "darwin" && existsSync3("/usr/bin/sandbox-exec")) {
    const probe = spawnSync("/usr/bin/sandbox-exec", ["-p", "(version 1)(allow default)", "/usr/bin/true"], {
      stdio: "ignore"
    });
    if (probe.status === 0) {
      cachedBackend = "macos-seatbelt";
      return cachedBackend;
    }
  }
  if (process.platform === "linux") {
    const probe = spawnSync("which", ["bwrap"], { stdio: "ignore" });
    if (probe.status === 0) {
      cachedBackend = "linux-bwrap";
      return cachedBackend;
    }
  }
  cachedBackend = "policy-only";
  return cachedBackend;
}
function sbStr(s) {
  return `"${String(s).replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}
function safeRealpath(p) {
  try {
    return realpathSync(p);
  } catch {
    return path8.resolve(p);
  }
}
function sandboxTmpDir() {
  const dir = path8.join(safeRealpath(os2.tmpdir()), "agentcli-sandbox-tmp");
  mkdirSync4(dir, { recursive: true });
  return safeRealpath(dir);
}
function buildSeatbeltProfile(cwd, tmpDir) {
  const realCwd = safeRealpath(cwd);
  const realHome = safeRealpath(os2.homedir());
  return [
    "(version 1)",
    "(allow default)",
    "(deny file-read*",
    `  (subpath ${sbStr(path8.join(realHome, ".ssh"))})`,
    `  (subpath ${sbStr(path8.join(realHome, ".aws"))})`,
    `  (subpath ${sbStr(path8.join(realHome, ".gnupg"))})`,
    `  (literal ${sbStr(path8.join(realHome, ".netrc"))}))`,
    "(deny file-write*)",
    "(allow file-write*",
    `  (subpath ${sbStr(realCwd)})`,
    `  (subpath ${sbStr(tmpDir)})`,
    '  (literal "/dev/null")',
    '  (literal "/dev/zero")',
    '  (literal "/dev/tty")',
    '  (literal "/dev/stdout")',
    '  (literal "/dev/stderr"))'
  ].join("\n");
}
function runSpawned(bin, args, { cwd, env, timeout = 6e4, maxBuffer = 1024 * 1024, onOutput } = {}) {
  return new Promise((resolve) => {
    const useGroup = process.platform !== "win32";
    const child = spawn2(bin, args, { cwd, env, stdio: ["ignore", "pipe", "pipe"], detached: useGroup });
    let stdout = "";
    let stderr = "";
    let totalBytes = 0;
    let killedReason = null;
    let killEscalation = null;
    const terminate = () => {
      try {
        if (useGroup && child.pid) process.kill(-child.pid, "SIGTERM");
        else child.kill("SIGTERM");
      } catch {
        try {
          child.kill("SIGTERM");
        } catch {
        }
      }
      killEscalation = setTimeout(() => {
        try {
          if (useGroup && child.pid) process.kill(-child.pid, "SIGKILL");
          else child.kill("SIGKILL");
        } catch {
        }
      }, 1e3);
      killEscalation.unref?.();
    };
    const timer = setTimeout(() => {
      killedReason = `timed out after ${Math.round(timeout / 1e3)}s`;
      terminate();
    }, timeout);
    const handleChunk = (isErr) => (buf) => {
      const text = buf.toString("utf8");
      totalBytes += buf.length;
      if (totalBytes > maxBuffer) {
        if (!killedReason) {
          killedReason = `output exceeded ${Math.round(maxBuffer / 1024)}KB`;
          terminate();
        }
        return;
      }
      if (isErr) stderr += text;
      else stdout += text;
      onOutput?.(text);
    };
    child.stdout.on("data", handleChunk(false));
    child.stderr.on("data", handleChunk(true));
    child.on("error", (err) => {
      clearTimeout(timer);
      if (killEscalation) clearTimeout(killEscalation);
      resolve(`ERROR: ${err.message}`);
    });
    child.on("close", (code) => {
      clearTimeout(timer);
      if (killEscalation) clearTimeout(killEscalation);
      if (killedReason) {
        const body = `${stdout}${stderr}`.trim();
        resolve(`exit ${code ?? "?"} (${killedReason})${body ? `
${body}` : ""}`);
        return;
      }
      if (code && code !== 0) {
        resolve(`exit ${code}
${stdout}${stderr}`.trim());
        return;
      }
      resolve(`${stdout}${stderr}` || "(no output)");
    });
  });
}
function execDirectAsync(command, { cwd, timeout = 6e4, maxBuffer = 1024 * 1024, onOutput } = {}) {
  return runSpawned("/bin/sh", ["-c", command], { cwd, env: process.env, timeout, maxBuffer, onOutput });
}
async function execSandboxedAsync(command, { cwd, timeout = 6e4, maxBuffer = 1024 * 1024, onOutput } = {}) {
  const blocked = checkSandboxPolicy(command);
  if (blocked) return blocked;
  const backend = detectSandboxBackend();
  const tmpDir = sandboxTmpDir();
  const env = { ...sanitizedEnv(process.env), TMPDIR: tmpDir };
  if (backend === "macos-seatbelt") {
    const profile = buildSeatbeltProfile(cwd, tmpDir);
    return await runSpawned("/usr/bin/sandbox-exec", ["-p", profile, "/bin/sh", "-c", command], {
      cwd,
      env,
      timeout,
      maxBuffer,
      onOutput
    });
  }
  if (backend === "linux-bwrap") {
    const realCwd = safeRealpath(cwd);
    return await runSpawned("bwrap", [
      "--ro-bind",
      "/",
      "/",
      "--bind",
      realCwd,
      realCwd,
      "--bind",
      tmpDir,
      tmpDir,
      "--dev",
      "/dev",
      "--proc",
      "/proc",
      "/bin/sh",
      "-c",
      command
    ], { cwd, env, timeout, maxBuffer, onOutput });
  }
  return await runSpawned("/bin/sh", ["-c", command], { cwd, env, timeout, maxBuffer, onOutput });
}
function formatSandboxStatus(enabled) {
  const backend = detectSandboxBackend();
  return [
    `sandbox run_bash: ${enabled ? "AKTIF" : "nonaktif"} (backend: ${backend})`,
    "perlindungan saat aktif: tulis file hanya di cwd, baca ~/.ssh|~/.aws|~/.gnupg ditolak, env rahasia dibersihkan",
    "ubah: /sandbox on | /sandbox off"
  ].join("\n");
}

// src/interfaces/cli/container.js
function createDefaultToolExecutor() {
  return createToolExecutor({
    fs: {
      readFile: readFileTool,
      writeFile: writeFileTool,
      editFile: editFileTool,
      listDir: listDirTool,
      glob: globTool,
      grep: grepTool
    },
    shell: {
      execDirect: execDirectAsync,
      execSandboxed: execSandboxedAsync
    },
    skills: {
      discover: discoverSkills,
      load: loadSkill
    },
    web: {
      fetch: webFetch,
      search: webSearch
    }
  });
}
var executeTool = createDefaultToolExecutor();
function createDefaultPorts() {
  return {
    sessions: fileSessionRepository,
    createCheckpoints: (sid) => new CheckpointStore(sid),
    skills: { discover: discoverSkills, load: loadSkill },
    loadProjectContext,
    executeTool,
    formatSandboxStatus,
    formatUndoResult
  };
}
function createAgentSession({ client, cwd, sandbox = false, mcp = null, ports = createDefaultPorts() }) {
  return new AgentSession({ client, cwd, sandbox, mcp, ports });
}

// src/interfaces/tui/components.jsx
import React from "react";
import { Box, Text, useInput } from "ink";
import Spinner from "ink-spinner";
import { readFileSync as readFileSync7 } from "node:fs";
import path9 from "node:path";
function formatDuration(ms) {
  if (ms == null || ms < 0) return "";
  if (ms < 1e3) return `${Math.round(ms)}ms`;
  return `${(ms / 1e3).toFixed(1)}s`;
}
var VERSION = (() => {
  try {
    return JSON.parse(readFileSync7(path9.join(packageRoot(import.meta.url), "package.json"), "utf8")).version;
  } catch {
    return "dev";
  }
})();
var shortModel = (m) => String(m ?? "").split("/").pop();
function providerHost(url) {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
function Header({ client, cwd }) {
  return /* @__PURE__ */ React.createElement(Box, { marginBottom: 1 }, /* @__PURE__ */ React.createElement(Box, { flexDirection: "column" }, /* @__PURE__ */ React.createElement(Text, { color: "#61afef" }, "  \u2588\u2588\u2588\u2588\u2588\u2588  "), /* @__PURE__ */ React.createElement(Text, { color: "#c678dd" }, " \u2588\u2588    \u2588\u2588 "), /* @__PURE__ */ React.createElement(Text, { color: "#98c379" }, " \u2588\u2588\u2588\u2588\u2588\u2588\u2588\u2588 "), /* @__PURE__ */ React.createElement(Text, { color: "#e5c07b" }, " \u2588\u2588    \u2588\u2588 "), /* @__PURE__ */ React.createElement(Text, { color: "#56b6c2" }, " \u2588\u2588    \u2588\u2588 ")), /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginLeft: 2 }, /* @__PURE__ */ React.createElement(Text, { bold: true, color: "white" }, "agentcli ", /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "v", VERSION)), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, providerHost(client.baseURL), " \xB7 ", shortModel(client.model)), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, cwd)));
}
function Notice() {
  return /* @__PURE__ */ React.createElement(
    Box,
    {
      borderStyle: "single",
      borderTop: false,
      borderBottom: false,
      borderRight: false,
      borderColor: "yellow",
      paddingLeft: 1,
      flexDirection: "column",
      marginBottom: 1
    },
    /* @__PURE__ */ React.createElement(Text, { bold: true }, "Tips"),
    /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "/help bantuan \xB7 /model ganti model \xB7 /resume sesi \xB7 /clear reset \xB7 /quit keluar"),
    /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "esc to dismiss")
  );
}
function ConfirmDialog({ question }) {
  return /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "yellow", paddingX: 1, flexDirection: "column", marginBottom: 1 }, /* @__PURE__ */ React.createElement(Text, null, question), /* @__PURE__ */ React.createElement(Text, { color: "yellow" }, "y = lanjutkan \xB7 n / esc = batalkan"));
}
function ModelPicker({ picker, activeModel }) {
  const MAX_VISIBLE = 10;
  const filtered = picker.filter ? picker.models.filter((m) => m.toLowerCase().includes(picker.filter.toLowerCase())) : picker.models;
  const idx = Math.min(picker.index, Math.max(0, filtered.length - 1));
  const start = Math.max(0, Math.min(idx - Math.floor(MAX_VISIBLE / 2), filtered.length - MAX_VISIBLE));
  const visible = filtered.slice(start, start + MAX_VISIBLE);
  return /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "cyan", paddingX: 1, flexDirection: "column", marginBottom: 1 }, /* @__PURE__ */ React.createElement(Text, { bold: true, color: "cyan" }, "Pilih model ", /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "(aktif: ", shortModel(activeModel), ")")), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "filter: ", picker.filter || "(ketik untuk menyaring atau nomor)"), visible.length ? visible.map((m, i) => {
    const realIdx = start + i;
    const selected = realIdx === idx;
    return /* @__PURE__ */ React.createElement(Text, { key: m, color: selected ? "cyan" : void 0, bold: selected }, selected ? "\u25B8 " : "  ", String(realIdx + 1).padStart(2), ". ", m, m === activeModel ? " *" : "");
  }) : /* @__PURE__ */ React.createElement(Text, { dimColor: true }, '  (tidak ada yang cocok \u2014 enter pakai "', picker.filter, '" sebagai ID literal)'), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "\u2191/\u2193 geser \xB7 enter pilih \xB7 esc batal (", filtered.length, " model)"));
}
function UserBlock({ text }) {
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1 }, /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "cyan", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, { color: "cyan" }, "> ", text)));
}
function AssistantBlock({ text }) {
  if (!text) return null;
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1 }, /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "green", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, null, text)));
}
function StreamingBlock({ text }) {
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1 }, /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "green", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, null, text, /* @__PURE__ */ React.createElement(Text, { color: "cyan" }, "\u258B"))));
}
function ActivityPanel({ activity, elapsedMs }) {
  const phase = activity?.phase || "Memproses\u2026";
  const roundLabel = activity?.round ? ` \xB7 ronde ${activity.round}/${activity.maxRounds}` : "";
  const timeLabel = elapsedMs > 0 ? ` \xB7 ${formatDuration(elapsedMs)}` : "";
  const reasoningLines = activity?.reasoning ? String(activity.reasoning).trim().split("\n").slice(-6).join("\n") : "";
  const outputLines = activity?.toolOutput ? String(activity.toolOutput).trimEnd().split("\n").slice(-8).join("\n") : "";
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1 }, /* @__PURE__ */ React.createElement(Box, null, /* @__PURE__ */ React.createElement(Text, { color: "cyan" }, /* @__PURE__ */ React.createElement(Spinner, { type: "dots" }), " "), /* @__PURE__ */ React.createElement(Text, { bold: true, color: "cyan" }, phase), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, roundLabel, timeLabel)), reasoningLines ? /* @__PURE__ */ React.createElement(
    Box,
    {
      borderStyle: "single",
      borderTop: false,
      borderBottom: false,
      borderRight: false,
      borderColor: "gray",
      paddingLeft: 1,
      marginTop: 0,
      flexDirection: "column"
    },
    /* @__PURE__ */ React.createElement(Text, { dimColor: true, italic: true }, "\u{1F4AD} ", reasoningLines, "\u258B")
  ) : null, outputLines ? /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "gray", paddingX: 1, marginLeft: 2, flexDirection: "column" }, /* @__PURE__ */ React.createElement(Text, { dimColor: true }, outputLines, /* @__PURE__ */ React.createElement(Text, { color: "yellow" }, "\u258B"))) : null);
}
function ToolBlock({ name, args, result, error, durationMs }) {
  const summary = summarizeToolArgs(name, args);
  const label = error ? `\u2717 ${name}` : `\u2699 ${name}`;
  const color = error ? "red" : "yellow";
  const dur = durationMs != null ? ` (${formatDuration(durationMs)})` : "";
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1, paddingLeft: 2 }, /* @__PURE__ */ React.createElement(Text, { color }, label, " ", /* @__PURE__ */ React.createElement(Text, { dimColor: true }, summary, dur)), result != null && /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "gray", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, { dimColor: true }, String(result).split("\n").slice(0, 8).join("\n"))));
}
function TextInput({ value, onChange, onSubmit, onCycleMode, disabled }) {
  useInput((data, key) => {
    if (key.ctrl && data === "u") {
      onChange("");
      return;
    }
    if (key.ctrl || key.meta) return;
    if (key.tab) {
      onCycleMode();
      return;
    }
    if (key.return) {
      onSubmit(value);
      return;
    }
    if (key.backspace || key.delete) {
      onChange(value.slice(0, -1));
      return;
    }
    if (key.upArrow || key.downArrow || key.pageUp || key.pageDown || key.escape) return;
    if (!data) return;
    const nl = data.search(/[\r\n]/);
    if (nl !== -1) {
      const head = value + data.slice(0, nl);
      onChange(head);
      onSubmit(head);
      return;
    }
    onChange(value + data);
  }, { isActive: !disabled });
  return null;
}

// src/interfaces/tui/App.jsx
function App({ client, cwd, initialPrompt, stream = true, resume = null, sandbox: initialSandbox = false }) {
  const initRef = useRef(null);
  if (!initRef.current) {
    const session = createAgentSession({ client, cwd, sandbox: initialSandbox });
    let blocks = [];
    if (resume) {
      const res = session.resume(resume);
      blocks = res.ok ? [...messagesToBlocks(session.messages), { kind: "assistant", text: `sesi dimuat: ${res.id} (${res.turns} turn)` }] : [{ kind: "assistant", text: `${res.reason} \u2014 mulai sesi baru` }];
    }
    initRef.current = { session, blocks };
  }
  const sessionRef = useRef(initRef.current.session);
  const mcpReadyRef = useRef(null);
  const { exit: inkExit } = useApp();
  const [messages, setMessages] = useState(initRef.current.blocks);
  const [staticEpoch, setStaticEpoch] = useState(0);
  const [busy, setBusy] = useState(false);
  const [input, setInput] = useState(initialPrompt ?? "");
  const [mode, setMode] = useState("auto");
  const [sandbox, setSandbox] = useState(Boolean(initialSandbox));
  const [pending, setPending] = useState(null);
  const [modelPicker, setModelPicker] = useState(null);
  const [modelName, setModelName] = useState(client.model);
  const [usageTick, setUsageTick] = useState(0);
  const [notice, setNotice] = useState(true);
  const [live, setLive] = useState("");
  const [activity, setActivity] = useState(null);
  const [elapsedMs, setElapsedMs] = useState(0);
  const liveRef = useRef("");
  const activityRef = useRef({ phase: "", round: 0, maxRounds: 0, reasoning: "", toolOutput: "" });
  const liveTimerRef = useRef(null);
  const busyStartRef = useRef(0);
  const busyRef = useRef(false);
  const modeRef = useRef("auto");
  useEffect(() => {
    const mgr = new McpManager(cwd);
    sessionRef.current.mcp = mgr;
    mcpReadyRef.current = mgr.reload().catch(() => {
    });
    return () => {
      clearTimeout(liveTimerRef.current);
      mgr.closeAll();
    };
  }, [cwd]);
  useEffect(() => {
    if (!busy) {
      setElapsedMs(0);
      return;
    }
    busyStartRef.current = Date.now();
    const id = setInterval(() => setElapsedMs(Date.now() - busyStartRef.current), 200);
    return () => clearInterval(id);
  }, [busy]);
  const scheduleLive = useCallback(() => {
    if (liveTimerRef.current) return;
    liveTimerRef.current = setTimeout(() => {
      liveTimerRef.current = null;
      setLive(liveRef.current);
      setActivity({ ...activityRef.current });
    }, 60);
  }, []);
  const flushActivity = useCallback((patch) => {
    Object.assign(activityRef.current, patch);
    setActivity({ ...activityRef.current });
  }, []);
  const resetLive = useCallback(() => {
    liveRef.current = "";
    activityRef.current.reasoning = "";
    activityRef.current.toolOutput = "";
    if (liveTimerRef.current) {
      clearTimeout(liveTimerRef.current);
      liveTimerRef.current = null;
    }
    setLive("");
    setActivity({ ...activityRef.current });
  }, []);
  const cycleMode = useCallback(() => {
    setMode((m) => {
      const next = m === "auto" ? "confirm" : "auto";
      modeRef.current = next;
      return next;
    });
  }, []);
  const push = useCallback((block) => setMessages((m) => [...m, block]), []);
  const exitApp = useCallback(() => {
    clearTimeout(liveTimerRef.current);
    sessionRef.current.close();
    inkExit();
  }, [inkExit]);
  const submit = useCallback(async (override) => {
    const text = String(override ?? input).trim();
    if (!text) return;
    if (text === "/exit" || text === "/quit" || text === "/q") {
      exitApp();
      return;
    }
    if (busyRef.current) return;
    const session = sessionRef.current;
    if (text.startsWith("/")) {
      setInput("");
      setBusy(true);
      busyRef.current = true;
      flushActivity({ phase: `Menjalankan ${text.split(" ")[0]}\u2026`, round: 0, maxRounds: 0, reasoning: "", toolOutput: "" });
      try {
        const cmd = await dispatchSlashCommand(session, text, {
          surface: "tui",
          ensureMcpReady: () => mcpReadyRef.current,
          onUsage: () => setUsageTick((t) => t + 1)
        });
        if (cmd.handled) {
          if (cmd.action === "exit") {
            exitApp();
            return;
          }
          if (cmd.action === "model") {
            let models = [];
            let fetchErr = null;
            try {
              models = await fetchModels(client, cmd.arg || void 0);
            } catch (err) {
              fetchErr = err;
            }
            if (cmd.arg && (models.includes(cmd.arg) || !models.length)) {
              switchModel(client, cmd.arg);
              setModelName(cmd.arg);
              push({ kind: "assistant", text: `model diganti \u2192 ${cmd.arg}` });
            } else if (fetchErr) {
              push({ kind: "assistant", text: `${fetchErr.message}
model aktif: ${client.model}
ketik manual: /model <model-id>` });
            } else if (!models.length) {
              push({ kind: "assistant", text: "tidak ada model yang cocok" });
            } else {
              setModelPicker({ models, filter: "", index: 0 });
            }
            return;
          }
          if (cmd.action === "sandbox-changed") {
            setSandbox(session.sandbox);
            push({ kind: "assistant", text: cmd.output });
            return;
          }
          if (cmd.action === "cleared") {
            setMessages([]);
            setStaticEpoch((e) => e + 1);
            setUsageTick((t) => t + 1);
            return;
          }
          if (cmd.action === "history-replaced") {
            setMessages([
              ...messagesToBlocks(session.messages),
              { kind: "assistant", text: cmd.output }
            ]);
            setStaticEpoch((e) => e + 1);
            setUsageTick((t) => t + 1);
            return;
          }
          if (cmd.output) push({ kind: "assistant", text: cmd.output });
          return;
        }
      } finally {
        setActivity(null);
        setBusy(false);
        busyRef.current = false;
      }
    }
    setInput("");
    setBusy(true);
    busyRef.current = true;
    flushActivity({ phase: "Menyiapkan konteks\u2026", round: 1, maxRounds: 25, reasoning: "", toolOutput: "" });
    push({ kind: "user", text });
    const confirm = (q) => {
      if (modeRef.current === "auto") {
        push({ kind: "tool", name: "confirm", args: { command: q }, result: "AUTO-APPROVED (auto mode)" });
        return Promise.resolve(true);
      }
      return new Promise((resolve) => setPending({ question: q, resolve }));
    };
    try {
      await mcpReadyRef.current;
      await runTurn(session, text, {
        confirm,
        stream,
        observer: {
          onRoundStart({ round, maxRounds }) {
            liveRef.current = "";
            flushActivity({ phase: "Menghubungi model\u2026", round, maxRounds, reasoning: "", toolOutput: "" });
          },
          onReasoningDelta(chunk) {
            activityRef.current.phase = "Model berpikir\u2026";
            activityRef.current.reasoning = (activityRef.current.reasoning + chunk).slice(-4e3);
            scheduleLive();
          },
          onToolCallDelta({ name, argBytes }) {
            activityRef.current.phase = `Menyiapkan tool: ${name}${argBytes ? ` (${argBytes} B)` : ""}\u2026`;
            scheduleLive();
          },
          onDelta(chunk) {
            activityRef.current.phase = "Menulis jawaban\u2026";
            activityRef.current.reasoning = "";
            liveRef.current += chunk;
            scheduleLive();
          },
          onUsage() {
            setUsageTick((t) => t + 1);
          },
          onAssistantMessage(msg, streamedText) {
            resetLive();
            if (msg.content) push({ kind: "assistant", text: msg.content });
            else if (streamedText) push({ kind: "assistant", text: streamedText });
          },
          onToolStart({ name, summary, round }) {
            const clipped = summary ? ` ${String(summary).slice(0, 60)}` : "";
            flushActivity({ phase: `Menjalankan \u2699 ${name}${clipped}`, round, toolOutput: "", reasoning: "" });
          },
          onToolOutput({ chunk }) {
            activityRef.current.toolOutput = (activityRef.current.toolOutput + chunk).slice(-4e3);
            scheduleLive();
          },
          onToolResult({ name, args, result, error, durationMs }) {
            flushActivity({ toolOutput: "" });
            push({ kind: "tool", name, args, result, error, durationMs });
          }
        }
      });
    } catch (err) {
      resetLive();
      push({ kind: "assistant", text: `error: ${err.message}` });
    } finally {
      setActivity(null);
      setBusy(false);
      busyRef.current = false;
    }
  }, [input, client, push, stream, scheduleLive, flushActivity, resetLive, exitApp]);
  useInput2((chars, key) => {
    if (key.ctrl && (chars === "c" || chars === "d" && !input)) {
      exitApp();
    }
  });
  useInput2((chars, key) => {
    if (!pending) return;
    if (/^y$/i.test(chars) || key.return) {
      pending.resolve(true);
      setPending(null);
    } else if (/^n$/i.test(chars) || key.escape) {
      pending.resolve(false);
      setPending(null);
    }
  }, { isActive: !!pending });
  useInput2((chars, key) => {
    if (!modelPicker) return;
    const filtered = modelPicker.filter ? modelPicker.models.filter((m) => m.toLowerCase().includes(modelPicker.filter.toLowerCase())) : modelPicker.models;
    const idx = Math.min(modelPicker.index, Math.max(0, filtered.length - 1));
    const commitPick = (rawFilter) => {
      const f = rawFilter.trim();
      const list = f ? modelPicker.models.filter((m) => m.toLowerCase().includes(f.toLowerCase())) : modelPicker.models;
      let chosen = list[Math.min(modelPicker.index, Math.max(0, list.length - 1))];
      if (!chosen && f) {
        const byNum = Number.parseInt(f, 10);
        chosen = Number.isInteger(byNum) && String(byNum) === f && byNum >= 1 && byNum <= modelPicker.models.length ? modelPicker.models[byNum - 1] : f;
      }
      setModelPicker(null);
      if (chosen) {
        switchModel(client, chosen);
        setModelName(chosen);
        push({ kind: "assistant", text: `model diganti \u2192 ${chosen}` });
      }
    };
    if (key.escape) {
      setModelPicker(null);
      push({ kind: "assistant", text: "pemilihan model dibatalkan" });
      return;
    }
    if (key.upArrow) {
      setModelPicker((p) => ({ ...p, index: Math.max(0, idx - 1) }));
      return;
    }
    if (key.downArrow) {
      setModelPicker((p) => ({ ...p, index: Math.min(Math.max(0, filtered.length - 1), idx + 1) }));
      return;
    }
    if (key.return) {
      commitPick(modelPicker.filter);
      return;
    }
    if (key.backspace || key.delete) {
      setModelPicker((p) => ({ ...p, filter: p.filter.slice(0, -1), index: 0 }));
      return;
    }
    if (key.ctrl || key.meta || !chars) return;
    const nl = chars.search(/[\r\n]/);
    if (nl !== -1) {
      commitPick(modelPicker.filter + chars.slice(0, nl));
      return;
    }
    setModelPicker((p) => ({ ...p, filter: p.filter + chars, index: 0 }));
  }, { isActive: !!modelPicker && !pending });
  useInput2((chars, key) => {
    if (key.escape) setNotice(false);
  }, { isActive: notice && !pending && !modelPicker });
  return /* @__PURE__ */ React2.createElement(Box2, { flexDirection: "column", height: "100%" }, /* @__PURE__ */ React2.createElement(Static, { key: staticEpoch, items: [{ kind: "header" }, ...messages] }, (m, i) => m.kind === "header" ? /* @__PURE__ */ React2.createElement(Header, { key: i, client, cwd }) : m.kind === "user" ? /* @__PURE__ */ React2.createElement(UserBlock, { key: i, text: m.text }) : m.kind === "assistant" ? /* @__PURE__ */ React2.createElement(AssistantBlock, { key: i, text: m.text }) : /* @__PURE__ */ React2.createElement(ToolBlock, { key: i, ...m })), /* @__PURE__ */ React2.createElement(Box2, { flexDirection: "column" }, notice && /* @__PURE__ */ React2.createElement(Notice, null), busy && live ? /* @__PURE__ */ React2.createElement(StreamingBlock, { text: live }) : null, busy && /* @__PURE__ */ React2.createElement(ActivityPanel, { activity, elapsedMs }), pending && /* @__PURE__ */ React2.createElement(ConfirmDialog, { question: pending.question }), modelPicker && /* @__PURE__ */ React2.createElement(ModelPicker, { picker: modelPicker, activeModel: modelName }), /* @__PURE__ */ React2.createElement(Box2, { marginTop: 1, flexDirection: "column" }, /* @__PURE__ */ React2.createElement(Text2, { dimColor: true }, mode === "auto" ? "auto mode: edits & safe commands auto-approved (shift+tab to cycle)" : "confirm mode: ask before edits & risky commands (shift+tab to cycle)"), /* @__PURE__ */ React2.createElement(Box2, { borderStyle: "round", borderColor: busy ? "gray" : "cyan", paddingX: 1 }, /* @__PURE__ */ React2.createElement(Text2, { color: "cyan" }, "> "), input ? /* @__PURE__ */ React2.createElement(Text2, null, input) : /* @__PURE__ */ React2.createElement(Text2, { dimColor: true }, pending || modelPicker ? "pilih di dialog atas\u2026" : "Type a message\u2026"), /* @__PURE__ */ React2.createElement(Text2, { inverse: true }, " "), /* @__PURE__ */ React2.createElement(
    TextInput,
    {
      value: input,
      onChange: setInput,
      onSubmit: submit,
      onCycleMode: cycleMode,
      disabled: !!pending || !!modelPicker
    }
  )), /* @__PURE__ */ React2.createElement(Box2, { justifyContent: "space-between" }, /* @__PURE__ */ React2.createElement(Text2, { dimColor: true }, "? /help \xB7 /quit atau Ctrl+C keluar"), /* @__PURE__ */ React2.createElement(Text2, { dimColor: true }, /* @__PURE__ */ React2.createElement(Text2, { color: mode === "auto" ? "green" : "yellow" }, mode), sandbox ? /* @__PURE__ */ React2.createElement(Text2, { color: "cyan" }, " \xB7 sandbox") : null, " \xB7 ", shortModel(modelName), " \xB7 ", sessionRef.current.usage.formatFooter(sessionRef.current.messages), usageTick < 0 ? "" : "")))));
}
export {
  App
};
