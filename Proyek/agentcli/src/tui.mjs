// src/tui.jsx
import React, { useState, useCallback, useRef, useEffect } from "react";
import { render, Box, Text, Static, useInput } from "ink";
import Spinner from "ink-spinner";
import { readFileSync as readFileSync7 } from "node:fs";

// src/tools.js
import { execSync } from "node:child_process";
import { readFileSync as readFileSync2, writeFileSync, statSync, readdirSync as readdirSync2 } from "node:fs";
import path4 from "node:path";

// src/skills.js
import { readdirSync, readFileSync } from "node:fs";
import path2 from "node:path";

// src/config.js
import os from "node:os";
import path from "node:path";
function configHome() {
  return process.env.AGENTCLI_HOME || os.homedir();
}
function configDir() {
  return path.join(configHome(), ".config", "agentcli");
}

// src/skills.js
import { fileURLToPath } from "node:url";
var BUNDLED_SKILLS = path2.resolve(path2.dirname(fileURLToPath(import.meta.url)), "..", "skills");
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
function discoverSkills(cwd) {
  const roots = [
    path2.join(cwd, "skills"),
    path2.join(cwd, ".agentcli", "skills"),
    path2.join(configDir(), "skills"),
    BUNDLED_SKILLS
  ];
  const seen = /* @__PURE__ */ new Set();
  const skills = [];
  for (const root of roots) {
    let entries;
    try {
      entries = readdirSync(root, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const e of entries) {
      if (!e.isDirectory()) continue;
      const file = path2.join(root, e.name, "SKILL.md");
      let text;
      try {
        text = readFileSync(file, "utf8");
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
        source: path2.dirname(file)
      });
    }
  }
  return skills;
}
function loadSkill(cwd, name) {
  return discoverSkills(cwd).find((s) => s.name === name)?.body ?? null;
}

// src/web.js
var USER_AGENT = "agentcli/0.1 (+https://github.com/agentcli)";
var MAX_REDIRECTS = 5;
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
function isPrivateHost(hostname) {
  const h = String(hostname ?? "").toLowerCase().replace(/^\[|\]$/g, "");
  if (!h) return true;
  if (h === "localhost" || h.endsWith(".localhost") || h.endsWith(".local") || h === "0.0.0.0") return true;
  if (h === "::1" || h === "::" || h.startsWith("fe80:") || h.startsWith("fc") || h.startsWith("fd") || h.startsWith("::ffff:")) {
    return true;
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
function htmlToText(html) {
  const src = String(html ?? "");
  const titleMatch = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(src);
  const title = titleMatch ? decodeHtmlEntities(titleMatch[1].replace(/\s+/g, " ").trim()) : "";
  const stripped = src.replace(/<!--[\s\S]*?-->/g, " ").replace(/<(script|style|noscript|svg|head)\b[^>]*>[\s\S]*?<\/\1>/gi, "\n").replace(/<(br|hr)\s*\/?>/gi, "\n").replace(/<\/(p|div|section|article|header|footer|nav|main|h[1-6]|li|tr|blockquote|pre)>/gi, "\n").replace(/<li\b[^>]*>/gi, "- ").replace(/<[^>]+>/g, " ");
  const text = decodeHtmlEntities(stripped).replace(/[ \t\f\v]+/g, " ").replace(/ *\n */g, "\n").replace(/\n{3,}/g, "\n\n").trim();
  return { title, text };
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
    return `ERROR: HTTP ${res.status} ${res.statusText} (${finalUrl})`;
  }
  const ct = (res.headers.get("content-type") ?? "").toLowerCase();
  const isText = !ct || ct.startsWith("text/") || ct.includes("json") || ct.includes("xml") || ct.includes("javascript");
  if (!isText) {
    return `ERROR: Unsupported binary content-type "${ct}" at ${finalUrl}`;
  }
  const raw = await res.text();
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
  if (!res.ok) {
    return `ERROR: search HTTP ${res.status} ${res.statusText}`;
  }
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

// src/sandbox.js
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, realpathSync } from "node:fs";
import os2 from "node:os";
import path3 from "node:path";
var SECRET_ENV_RE = /(API_KEY|SECRET|TOKEN|PASSWORD|PASSWD|PRIVATE_KEY|CREDENTIAL|AUTH_KEY|SESSION_KEY|^AWS_|^GH_|^GITHUB_|^NPM_|^OPENAI_|^ANTHROPIC_|^GEMINI_|^GROQ_|^DEEPSEEK_|^OPENROUTER_)/i;
var SANDBOX_DENY_RE = /(^|[;&|\s])sudo\b|(~|\$HOME|\/Users\/[^/\s]+|\/home\/[^/\s]+)\/\.(ssh|aws|gnupg|netrc)\b|\/etc\/(shadow|sudoers)\b|\bid_(rsa|ed25519)\b/;
var cachedBackend = null;
function detectSandboxBackend() {
  if (cachedBackend) return cachedBackend;
  if (process.platform === "darwin" && existsSync("/usr/bin/sandbox-exec")) {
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
function sanitizedEnv(baseEnv = process.env) {
  const clean = {};
  for (const [k, v] of Object.entries(baseEnv)) {
    if (v === void 0) continue;
    if (SECRET_ENV_RE.test(k)) continue;
    clean[k] = v;
  }
  return clean;
}
function sbStr(s) {
  return `"${String(s).replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}
function safeRealpath(p) {
  try {
    return realpathSync(p);
  } catch {
    return path3.resolve(p);
  }
}
function sandboxTmpDir() {
  const dir = path3.join(safeRealpath(os2.tmpdir()), "agentcli-sandbox-tmp");
  mkdirSync(dir, { recursive: true });
  return safeRealpath(dir);
}
function buildSeatbeltProfile(cwd, tmpDir) {
  const realCwd = safeRealpath(cwd);
  const realHome = safeRealpath(os2.homedir());
  return [
    "(version 1)",
    "(allow default)",
    "(deny file-read*",
    `  (subpath ${sbStr(path3.join(realHome, ".ssh"))})`,
    `  (subpath ${sbStr(path3.join(realHome, ".aws"))})`,
    `  (subpath ${sbStr(path3.join(realHome, ".gnupg"))})`,
    `  (literal ${sbStr(path3.join(realHome, ".netrc"))}))`,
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
function checkSandboxPolicy(command) {
  const cmd = String(command ?? "");
  if (SANDBOX_DENY_RE.test(cmd)) {
    return "SANDBOX BLOCKED: access to sensitive credential paths or sudo is not allowed in sandbox mode";
  }
  return null;
}
function execSandboxed(command, { cwd, timeout = 6e4, maxBuffer = 1024 * 1024 } = {}) {
  const blocked = checkSandboxPolicy(command);
  if (blocked) return blocked;
  const backend = detectSandboxBackend();
  const tmpDir = sandboxTmpDir();
  const env = { ...sanitizedEnv(process.env), TMPDIR: tmpDir };
  const execOpts = {
    cwd,
    env,
    encoding: "utf8",
    timeout,
    maxBuffer,
    stdio: ["ignore", "pipe", "pipe"]
  };
  try {
    let out;
    if (backend === "macos-seatbelt") {
      const profile = buildSeatbeltProfile(cwd, tmpDir);
      out = execFileSync("/usr/bin/sandbox-exec", ["-p", profile, "/bin/sh", "-c", command], execOpts);
    } else if (backend === "linux-bwrap") {
      const realCwd = safeRealpath(cwd);
      out = execFileSync("bwrap", [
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
      ], execOpts);
    } else {
      out = execFileSync("/bin/sh", ["-c", command], execOpts);
    }
    return out || "(no output)";
  } catch (err) {
    const o = err.stdout || "";
    const e = err.stderr || "";
    return `exit ${err.status ?? "?"}
${o}${e}`.trim() || String(err.message);
  }
}
function formatSandboxStatus(enabled) {
  const backend = detectSandboxBackend();
  return [
    `sandbox run_bash: ${enabled ? "AKTIF" : "nonaktif"} (backend: ${backend})`,
    "perlindungan saat aktif: tulis file hanya di cwd, baca ~/.ssh|~/.aws|~/.gnupg ditolak, env rahasia dibersihkan",
    "ubah: /sandbox on | /sandbox off"
  ].join("\n");
}

// src/tools.js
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
var SKIP_DIRS = /* @__PURE__ */ new Set(["node_modules", ".git"]);
function walkFiles(root, maxFiles = 5e3) {
  const out = [];
  const visit = (dir, rel) => {
    if (out.length >= maxFiles) return;
    let entries;
    try {
      entries = readdirSync2(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const e of entries) {
      if (out.length >= maxFiles) return;
      const child = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) {
        if (!SKIP_DIRS.has(e.name) && !e.name.startsWith(".")) visit(path4.join(dir, e.name), child);
      } else if (e.isFile()) {
        out.push(child);
      }
    }
  };
  visit(root, "");
  return out;
}
var RISKY = /\brm\s+-[rf]|mkfs|dd\s+if=|shutdown|reboot|:\(\)\{|chmod\s+-R\s+777\s+\/|git\s+push\s+--force|git\s+reset\s+--hard|git\s+clean\s+-[a-z]*f|\bsudo\b|curl[^|]*\|\s*(ba)?sh/;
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
async function executeTool(name, args, {
  cwd,
  confirm,
  onBeforeWrite,
  allowPrivateWeb = false,
  mcp = null,
  sandbox = false
}) {
  switch (name) {
    case "read_file": {
      const p = path4.resolve(cwd, args.path);
      const stat = statSync(p);
      if (stat.size > 256 * 1024) return `[file too large: ${stat.size} bytes]`;
      return readFileSync2(p, "utf8");
    }
    case "write_file": {
      const p = path4.resolve(cwd, args.path);
      let old = null;
      try {
        old = readFileSync2(p, "utf8");
      } catch {
      }
      if (old !== null && old === args.content) return `unchanged ${args.path} (content identical)`;
      if (old !== null) {
        const diff = diffText(old, args.content) ?? `(${old.split("\n").length} \u2192 ${args.content.split("\n").length} lines, too large for diff preview)`;
        if (!await confirm(`Overwrite ${args.path}?
${diff}`)) return "CANCELLED by user";
      }
      onBeforeWrite?.(p);
      writeFileSync(p, args.content);
      return `wrote ${args.path} (${args.content.length} bytes)`;
    }
    case "list_dir": {
      const p = path4.resolve(cwd, args.path);
      const entries = readdirSync2(p, { withFileTypes: true });
      return entries.slice(0, 200).map((e) => `${e.isDirectory() ? "d" : "-"} ${e.name}`).join("\n") || "(empty)";
    }
    case "edit_file": {
      const p = path4.resolve(cwd, args.path);
      const src = readFileSync2(p, "utf8");
      const count = src.split(args.old_string).length - 1;
      if (count === 0) {
        return `ERROR: old_string not found in ${args.path}. Read the file again and copy the text exactly, including whitespace.`;
      }
      if (count > 1 && !args.replace_all) {
        return `ERROR: old_string occurs ${count} times in ${args.path}. Add surrounding context to make it unique, or set replace_all=true.`;
      }
      const next = args.replace_all && count > 1 ? src.replaceAll(args.old_string, args.new_string) : src.replace(args.old_string, args.new_string);
      const diff = diffText(src, next) ?? `(${src.split("\n").length} \u2192 ${next.split("\n").length} lines, too large for diff preview)`;
      if (!await confirm(`Edit ${args.path}?
${diff}`)) return "CANCELLED by user";
      onBeforeWrite?.(p);
      writeFileSync(p, next);
      return `edited ${args.path} (${count} occurrence${count > 1 ? "s" : ""} replaced)`;
    }
    case "glob": {
      const base = path4.resolve(cwd, args.path ?? ".");
      const re = globToRegex(args.pattern);
      const files = walkFiles(base);
      const hits = files.filter((f) => re.test(f));
      if (!hits.length) return "(no matches)";
      const shown = hits.slice(0, 200);
      return shown.join("\n") + (hits.length > shown.length ? `
(...${hits.length - shown.length} more)` : "");
    }
    case "grep": {
      const target = path4.resolve(cwd, args.path ?? ".");
      const re = new RegExp(args.pattern);
      const stat = statSync(target);
      const files = stat.isFile() ? [target] : walkFiles(target);
      const nameRe = args.include ? globToRegex(args.include) : null;
      const lines = [];
      for (const f of files) {
        if (nameRe && !nameRe.test(path4.basename(f))) continue;
        let content;
        try {
          content = readFileSync2(path4.resolve(target, f), "utf8");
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
    case "run_bash": {
      if (RISKY.test(args.command) && !await confirm(`Run risky command?
  $ ${args.command}`)) {
        return "CANCELLED by user";
      }
      if (sandbox) {
        return execSandboxed(args.command, { cwd, timeout: 6e4, maxBuffer: 1024 * 1024 });
      }
      try {
        const out = execSync(args.command, {
          cwd,
          encoding: "utf8",
          timeout: 6e4,
          // batas keras 60 detik per command: mencegah model
          // menjalankan perintah interaktif yang menggantung seluruh agent
          maxBuffer: 1024 * 1024,
          // batas output 1MB: mencegah cat log raksasa membuat memori meledak
          stdio: ["ignore", "pipe", "pipe"]
          // stdin ditutup: perintah interaktif langsung EOF, tidak menunggu input
        });
        return out || "(no output)";
      } catch (err) {
        const o = err.stdout || "";
        const e = err.stderr || "";
        return `exit ${err.status ?? "?"}
${o}${e}`.trim() || String(err.message);
      }
    }
    case "skill": {
      const body = loadSkill(cwd, args.name);
      if (body === null) {
        const names = discoverSkills(cwd).map((s) => s.name);
        return names.length ? `ERROR: unknown skill "${args.name}". Available: ${names.join(", ")}` : "ERROR: no skills found. Create skills/<name>/SKILL.md or ~/.config/agentcli/skills/<name>/SKILL.md.";
      }
      return body.trim() || `(skill "${args.name}" is empty)`;
    }
    case "web_fetch": {
      return await webFetch(args.url, {
        maxChars: args.max_chars ?? 2e4,
        allowPrivate: allowPrivateWeb
      });
    }
    case "web_search": {
      return await webSearch(args.query, {
        maxResults: args.max_results ?? 5,
        allowPrivate: allowPrivateWeb
      });
    }
    default:
      if (mcp?.isMcpTool(name)) {
        return await mcp.callTool(name, args);
      }
      return `unknown tool: ${name}`;
  }
}

// src/prompt.js
import { readFileSync as readFileSync3, statSync as statSync2 } from "node:fs";
import path5 from "node:path";
var MAX_CONTEXT_BYTES = 12 * 1024;
var CONTEXT_FILES = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
var SYSTEM = `You are a CLI coding agent working in the user's project directory.
Be terse and concrete. Use tools to read files, list directories, and run commands
instead of guessing. Prefer the smallest correct change. After edits, summarize what
you changed and why. Never invent file contents \u2014 read before editing.`;
function loadProjectContext(cwd) {
  for (const name of CONTEXT_FILES) {
    const p = path5.join(cwd, name);
    try {
      if (statSync2(p).size > MAX_CONTEXT_BYTES) {
        return readFileSync3(p, "utf8").slice(0, MAX_CONTEXT_BYTES) + "\n[... truncated]";
      }
      return readFileSync3(p, "utf8");
    } catch {
    }
  }
  return "";
}
function buildSystem(cwd) {
  let prompt = SYSTEM;
  const ctx = loadProjectContext(cwd);
  if (ctx) prompt += `

Project context (AGENTS.md/CLAUDE.md/GEMINI.md), follow it when relevant:
${ctx}`;
  const skills = discoverSkills(cwd);
  if (skills.length) {
    const catalog = skills.map((s) => `- ${s.name}: ${s.description.slice(0, 200)}`).join("\n");
    prompt += `

Available skills \u2014 load one with the skill tool before using it:
${catalog}`;
  }
  return prompt;
}

// src/repl.js
import readline from "node:readline/promises";

// src/usage.js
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
  /**
   * Catat penggunaan dari satu panggilan chat().
   *
   * @param {{promptTokens: number, completionTokens: number, totalTokens?: number, estimated?: boolean}} usage
   * @param {string} model
   */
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
  /**
   * Ringkasan teks multi-baris untuk perintah `/stats` dan `/cost`.
   *
   * @param {Array<object>} messages
   * @param {string} model
   * @returns {string}
   */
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
  /**
   * Ringkasan satu baris untuk footer TUI.
   *
   * @param {Array<object>} messages
   * @returns {string}
   */
  formatFooter(messages) {
    const tok = this.totalTokens > 0 ? `${this.hasEstimated ? "~" : ""}${formatTokenCount(this.totalTokens)} tok` : `~${formatTokenCount(estimateMessagesTokens(messages))} ctx`;
    return this.hasCost ? `${tok} \xB7 ${formatUsd(this.costUsd)}` : tok;
  }
};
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

// src/session.js
import { mkdirSync as mkdirSync2, readdirSync as readdirSync3, readFileSync as readFileSync4, writeFileSync as writeFileSync2, unlinkSync } from "node:fs";
import path6 from "node:path";
var MAX_SESSIONS = 50;
function safeSessionId(id) {
  const clean = String(id ?? "").trim();
  if (!clean || clean === "." || clean === ".." || !/^[a-zA-Z0-9._-]+$/.test(clean)) {
    throw new Error(`Invalid session id: ${id}`);
  }
  return clean;
}
function sessionsDir() {
  return path6.join(configDir(), "sessions");
}
function createSessionId() {
  const ts = (/* @__PURE__ */ new Date()).toISOString().replace(/[-:]/g, "").replace(/\..+$/, "").replace("T", "-");
  const rand = Math.random().toString(36).slice(2, 6);
  return `${ts}-${rand}`;
}
function saveSession({ id, cwd, model, messages }) {
  const safeId2 = safeSessionId(id);
  const dir = sessionsDir();
  mkdirSync2(dir, { recursive: true });
  const payload = {
    id: safeId2,
    cwd,
    model,
    updatedAt: Date.now(),
    messages
  };
  writeFileSync2(path6.join(dir, `${safeId2}.json`), JSON.stringify(payload));
  pruneSessions();
  return safeId2;
}
function pruneSessions() {
  try {
    const files = readdirSync3(sessionsDir()).filter((f) => f.endsWith(".json")).map((f) => {
      const p = path6.join(sessionsDir(), f);
      try {
        return { file: p, updatedAt: JSON.parse(readFileSync4(p, "utf8")).updatedAt ?? 0 };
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
function listSessions({ cwd, limit = 20 } = {}) {
  let files;
  try {
    files = readdirSync3(sessionsDir()).filter((f) => f.endsWith(".json"));
  } catch {
    return [];
  }
  const out = [];
  for (const f of files) {
    try {
      const data = JSON.parse(readFileSync4(path6.join(sessionsDir(), f), "utf8"));
      if (cwd && data.cwd !== cwd) continue;
      const msgs = Array.isArray(data.messages) ? data.messages : [];
      const firstUser = msgs.find((m) => m.role === "user")?.content;
      const preview = typeof firstUser === "string" ? firstUser.replace(/\s+/g, " ").trim().slice(0, 60) : "";
      out.push({
        id: data.id ?? f.replace(/\.json$/, ""),
        cwd: data.cwd ?? "?",
        model: data.model ?? "?",
        updatedAt: data.updatedAt ?? 0,
        turns: msgs.filter((m) => m.role === "user").length,
        preview
      });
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
function readSession(id) {
  try {
    const safeId2 = safeSessionId(id);
    return JSON.parse(readFileSync4(path6.join(sessionsDir(), `${safeId2}.json`), "utf8"));
  } catch {
    return null;
  }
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
function messagesToBlocks(messages) {
  const blocks = [];
  const callById = /* @__PURE__ */ new Map();
  for (const m of messages ?? []) {
    if (m.role === "user" && m.content) {
      blocks.push({ kind: "user", text: String(m.content) });
    } else if (m.role === "assistant") {
      if (m.content) blocks.push({ kind: "assistant", text: String(m.content) });
      for (const tc of m.tool_calls ?? []) {
        let args = {};
        try {
          args = JSON.parse(tc.function?.arguments || "{}");
        } catch {
        }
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

// src/checkpoint.js
import { mkdirSync as mkdirSync3, readFileSync as readFileSync5, writeFileSync as writeFileSync3, statSync as statSync3, unlinkSync as unlinkSync2, existsSync as existsSync2 } from "node:fs";
import path7 from "node:path";
var MAX_CHECKPOINTS = 30;
var MAX_SNAPSHOT_BYTES = 512 * 1024;
function checkpointsDir() {
  return path7.join(configDir(), "checkpoints");
}
function safeId(id) {
  const clean = String(id ?? "").trim();
  if (!clean || clean === "." || clean === ".." || !/^[a-zA-Z0-9._-]+$/.test(clean)) {
    throw new Error(`Invalid checkpoint session id: ${id}`);
  }
  return clean;
}
var CheckpointStore = class {
  /**
   * @param {string} sessionId
   */
  constructor(sessionId) {
    this.items = [];
    this.draft = null;
    this.sessionId = null;
    this.reset(sessionId);
  }
  /**
   * Pindah ke sessionId baru (mis. saat `/clear` atau `/resume`) dan muat
   * checkpoint milik sesi tersebut bila ada di disk.
   *
   * @param {string} sessionId
   */
  reset(sessionId) {
    this.sessionId = safeId(sessionId);
    this.draft = null;
    this.items = this.#load();
  }
  #filePath() {
    return path7.join(checkpointsDir(), `${this.sessionId}.json`);
  }
  #load() {
    try {
      const data = JSON.parse(readFileSync5(this.#filePath(), "utf8"));
      return Array.isArray(data) ? data : [];
    } catch {
      return [];
    }
  }
  #save() {
    try {
      mkdirSync3(checkpointsDir(), { recursive: true });
      writeFileSync3(this.#filePath(), JSON.stringify(this.items));
    } catch {
    }
  }
  /**
   * Mulai rekaman turn baru sebelum pesan user dikirim ke model.
   *
   * @param {string} label       - teks permintaan user
   * @param {number} convoLength - panjang array messages sebelum turn ini dimulai
   */
  beginTurn(label, convoLength) {
    this.draft = {
      id: Date.now(),
      createdAt: Date.now(),
      label: String(label ?? "").replace(/\s+/g, " ").trim().slice(0, 60),
      convoLength,
      files: {}
    };
  }
  /**
   * Snapshot satu file sebelum dimodifikasi.
   * Hanya merekam kondisi PERTAMA dalam satu turn agar beberapa edit beruntun
   * tetap kembali ke kondisi awal sebelum turn.
   *
   * @param {string} absPath - path absolut file target
   */
  captureFile(absPath) {
    if (!this.draft) return;
    const p = path7.resolve(absPath);
    if (Object.prototype.hasOwnProperty.call(this.draft.files, p)) return;
    try {
      const st = statSync3(p);
      if (st.size > MAX_SNAPSHOT_BYTES) {
        this.draft.files[p] = { existed: true, skipped: true, content: null };
      } else {
        this.draft.files[p] = { existed: true, skipped: false, content: readFileSync5(p, "utf8") };
      }
    } catch {
      this.draft.files[p] = { existed: false, skipped: false, content: null };
    }
  }
  /**
   * Simpan draft turn ke daftar checkpoint bila ada minimal satu file yang berubah.
   *
   * @returns {object|null} checkpoint tersimpan, atau null bila turn tidak mengubah file
   */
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
  /** @returns {Array<object>} */
  list() {
    return this.items;
  }
  /**
   * Kembalikan perubahan file dari checkpoint terakhir atau dari checkpoint bernomor `ref`
   * (1-based) secara berurutan mundur (cascade), sekaligus mundurkan `messages` jika diberikan.
   *
   * @param {string|number|null} [ref]  - nomor 1-based (null = checkpoint terakhir)
   * @param {Array<object>|null} [messages] - array percakapan yang ikut dimundurkan
   * @returns {{ok: boolean, reason?: string, undoneCount?: number, restored?: string[], deleted?: string[], skipped?: string[], label?: string}}
   */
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
          mkdirSync3(path7.dirname(filePath), { recursive: true });
          writeFileSync3(filePath, snap.content);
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
  /**
   * Format daftar checkpoint untuk perintah `/checkpoints`.
   *
   * @param {string} cwd
   * @returns {string}
   */
  formatList(cwd) {
    if (!this.items.length) return "belum ada checkpoint pada sesi ini";
    return this.items.map((cp, i) => {
      const when = new Date(cp.createdAt).toISOString().slice(0, 16).replace("T", " ");
      const files = Object.keys(cp.files).map((f) => path7.relative(cwd, f) || f);
      return `${String(i + 1).padStart(2)}. [${when}] "${cp.label}" (${files.length} file: ${files.join(", ")})`;
    }).join("\n");
  }
};
function formatUndoResult(res, cwd) {
  if (!res.ok) return res.reason;
  const rel = (p) => path7.relative(cwd, p) || p;
  const lines = [`undo berhasil (${res.undoneCount} checkpoint dikembalikan \u2014 "${res.label}")`];
  for (const f of res.restored) lines.push(`  dipulihkan: ${rel(f)}`);
  for (const f of res.deleted) lines.push(`  dihapus   : ${rel(f)}`);
  for (const f of res.skipped) lines.push(`  dilewati  : ${rel(f)} (>512KB)`);
  return lines.join("\n");
}

// src/mcp.js
import { readFileSync as readFileSync6 } from "node:fs";
import path8 from "node:path";
import { spawn } from "node:child_process";
var REQUEST_TIMEOUT_MS = 2e4;
function sanitizeName(s) {
  return String(s ?? "").replace(/[^a-zA-Z0-9_-]/g, "_");
}
function loadMcpConfig(cwd) {
  const candidates = [
    path8.join(configDir(), "mcp.json"),
    path8.join(cwd, ".agentcli", "mcp.json")
  ];
  const servers = {};
  const sources = [];
  for (const file of candidates) {
    let parsed;
    try {
      parsed = JSON.parse(readFileSync6(file, "utf8"));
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
        cwd: typeof cfg.cwd === "string" ? path8.resolve(path8.dirname(file), cfg.cwd) : cwd,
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
  /** Mulai child process, handshake initialize, dan ambil daftar tool. */
  async connect() {
    this.proc = spawn(this.cfg.command, this.cfg.args, {
      cwd: this.cfg.cwd,
      env: { ...process.env, ...this.cfg.env },
      stdio: ["pipe", "pipe", "pipe"]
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
  /** Kirim JSON-RPC request dan tunggu balasannya. */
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
  /** Kirim JSON-RPC notification (tanpa id & tanpa menunggu respons). */
  notify(method, params) {
    if (!this.proc || this.closed) return;
    try {
      this.proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", method, params }) + "\n");
    } catch {
    }
  }
  /** Panggil satu tool MCP dan konversi blok content menjadi string. */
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
  /** Tutup child process secara bersih. */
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
  /**
   * Buat manager dan langsung hubungkan semua server dari mcp.json (jika ada).
   * Bila tidak ada mcp.json, tidak ada proses apa pun yang di-spawn.
   *
   * @param {string} cwd
   * @returns {Promise<McpManager>}
   */
  static async create(cwd) {
    const mgr = new _McpManager(cwd);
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
        this.serverStates.push({ name, status: "connected", tools: toolNames, source: cfg.source });
      } catch (err) {
        client.close();
        this.serverStates.push({ name, status: "error", error: err.message, tools: [], source: cfg.source });
      }
    }));
  }
  /** Definisi tool format OpenAI siap digabung dengan TOOL_DEFS. */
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
        "belum ada server MCP terkonfigurasi",
        `tambahkan mcpServers di ${path8.join(configDir(), "mcp.json")} atau .agentcli/mcp.json`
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
  /** Matikan semua child process server MCP. */
  closeAll() {
    for (const client of this.clients.values()) client.close();
    this.clients.clear();
    this.toolMap.clear();
    this.serverStates = [];
  }
};

// src/repl.js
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

// src/tui.jsx
var MAX_TOOL_ROUNDS = 25;
var VERSION = (() => {
  try {
    return JSON.parse(readFileSync7(new URL("../package.json", import.meta.url), "utf8")).version;
  } catch {
    return "dev";
  }
})();
var shortModel = (m) => m.split("/").pop();
function providerHost(url) {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
function App({ client, cwd, initialPrompt, stream = true, resume = null, sandbox: initialSandbox = false }) {
  const initRef = useRef(null);
  if (!initRef.current) {
    let sid = createSessionId();
    let convo = [{ role: "system", content: buildSystem(cwd) }];
    let blocks = [];
    if (resume) {
      const ref = resume === true ? "1" : resume;
      const loaded = loadSession(ref);
      if (loaded) {
        sid = loaded.id;
        convo = Array.isArray(loaded.messages) ? [...loaded.messages] : [];
        if (convo[0]?.role !== "system") convo.unshift({ role: "system", content: buildSystem(cwd) });
        const turns = convo.filter((m) => m.role === "user").length;
        blocks = [
          ...messagesToBlocks(convo),
          { kind: "assistant", text: `sesi dimuat: ${sid} (${turns} turn)` }
        ];
      } else {
        blocks = [{ kind: "assistant", text: `sesi "${ref}" tidak ditemukan \u2014 mulai sesi baru` }];
      }
    }
    initRef.current = { sid, convo, blocks };
  }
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
  const liveRef = useRef("");
  const liveTimerRef = useRef(null);
  const busyRef = useRef(false);
  const modeRef = useRef("auto");
  const sandboxRef = useRef(Boolean(initialSandbox));
  const sessionIdRef = useRef(initRef.current.sid);
  const usageRef = useRef(new UsageTracker());
  const checkpointsRef = useRef(null);
  if (!checkpointsRef.current) checkpointsRef.current = new CheckpointStore(initRef.current.sid);
  const mcpRef = useRef(null);
  const mcpReadyRef = useRef(null);
  const convoRef = useRef(initRef.current.convo);
  useEffect(() => {
    const mgr = new McpManager(cwd);
    mcpRef.current = mgr;
    mcpReadyRef.current = mgr.reload().catch(() => {
    });
    return () => {
      mgr.closeAll();
    };
  }, [cwd]);
  const onUsage = useCallback((u) => {
    usageRef.current.record(u, client.model);
    setUsageTick((t) => t + 1);
  }, [client]);
  const scheduleLive = useCallback(() => {
    if (liveTimerRef.current) return;
    liveTimerRef.current = setTimeout(() => {
      liveTimerRef.current = null;
      setLive(liveRef.current);
    }, 60);
  }, []);
  const resetLive = useCallback(() => {
    liveRef.current = "";
    if (liveTimerRef.current) {
      clearTimeout(liveTimerRef.current);
      liveTimerRef.current = null;
    }
    setLive("");
  }, []);
  useEffect(() => () => clearTimeout(liveTimerRef.current), []);
  const cycleMode = useCallback(() => {
    setMode((m) => {
      const next = m === "auto" ? "confirm" : "auto";
      modeRef.current = next;
      return next;
    });
  }, []);
  const push = useCallback((block) => setMessages((m) => [...m, block]), []);
  const submit = useCallback(async (override) => {
    const text = String(override ?? input).trim();
    if (!text || busyRef.current) return;
    if (text === "/exit" || text === "/quit") {
      mcpRef.current?.closeAll();
      process.exit(0);
    }
    if (text === "/help") {
      push({
        kind: "assistant",
        text: [
          "/help            bantuan ini",
          "/model [f|id]    daftar/pilih/ganti model",
          "/skills [nama]   daftar skill / tampilkan isi",
          "/mcp [reload]    status server MCP & daftar tool",
          "/sandbox [on|off] status/toggle sandbox run_bash",
          "/sessions        daftar sesi tersimpan",
          "/resume [no|id]  lanjutkan sesi sebelumnya",
          "/checkpoints     daftar checkpoint file",
          "/undo [no]       kembalikan file & giliran terakhir",
          "/stats (/cost)   statistik token & estimasi biaya",
          "/compact [fokus] padatkan riwayat percakapan lama",
          "/clear           reset riwayat percakapan",
          "/exit            keluar",
          "shift+tab        ganti mode auto/confirm",
          "esc              tutup notice"
        ].join("\n")
      });
      setInput("");
      return;
    }
    if (text === "/model" || text.startsWith("/model ")) {
      const arg = text.slice("/model".length).trim();
      setInput("");
      setBusy(true);
      busyRef.current = true;
      let models = [];
      let fetchErr = null;
      try {
        models = await fetchModels(client, arg || void 0);
      } catch (err) {
        fetchErr = err;
      } finally {
        setBusy(false);
        busyRef.current = false;
      }
      if (arg && (models.includes(arg) || !models.length)) {
        switchModel(client, arg);
        setModelName(arg);
        push({ kind: "assistant", text: `model diganti \u2192 ${arg}` });
        return;
      }
      if (fetchErr) {
        push({
          kind: "assistant",
          text: `${fetchErr.message}
model aktif: ${client.model}
ketik manual: /model <model-id>`
        });
        return;
      }
      if (!models.length) {
        push({ kind: "assistant", text: "tidak ada model yang cocok" });
        return;
      }
      setModelPicker({ models, filter: "", index: 0 });
      return;
    }
    if (text === "/skills" || text.startsWith("/skills ")) {
      const arg = text.slice("/skills".length).trim();
      const skills = discoverSkills(cwd);
      if (!arg) {
        push({
          kind: "assistant",
          text: skills.length ? skills.map((s) => `${s.name} \u2014 ${s.description}
  ${s.source}`).join("\n\n") : "belum ada skill \u2014 buat skills/<nama>/SKILL.md atau ~/.config/agentcli/skills/<nama>/SKILL.md"
        });
      } else {
        const body = loadSkill(cwd, arg);
        push({
          kind: "assistant",
          text: body ? body.trim() : `skill "${arg}" tidak ditemukan (tersedia: ${skills.map((s) => s.name).join(", ") || "tidak ada"})`
        });
      }
      setInput("");
      return;
    }
    if (text === "/mcp" || text.startsWith("/mcp ")) {
      const arg = text.slice("/mcp".length).trim();
      setInput("");
      setBusy(true);
      busyRef.current = true;
      try {
        await mcpReadyRef.current;
        if (arg === "reload") await mcpRef.current?.reload();
        push({ kind: "assistant", text: mcpRef.current?.formatStatus() ?? "MCP belum siap" });
      } finally {
        setBusy(false);
        busyRef.current = false;
      }
      return;
    }
    if (text === "/sandbox" || text.startsWith("/sandbox ")) {
      const arg = text.slice("/sandbox".length).trim().toLowerCase();
      let next = sandboxRef.current;
      if (arg === "on" || arg === "1" || arg === "true") next = true;
      else if (arg === "off" || arg === "0" || arg === "false") next = false;
      sandboxRef.current = next;
      setSandbox(next);
      push({ kind: "assistant", text: formatSandboxStatus(next) });
      setInput("");
      return;
    }
    if (text === "/sessions") {
      push({ kind: "assistant", text: formatSessions(listSessions()) });
      setInput("");
      return;
    }
    if (text === "/resume" || text.startsWith("/resume ")) {
      const arg = text.slice("/resume".length).trim();
      if (!arg) {
        const sessions = listSessions();
        const body = formatSessions(sessions);
        push({
          kind: "assistant",
          text: sessions.length ? `${body}

lanjutkan: /resume <nomor|id>` : body
        });
        setInput("");
        return;
      }
      const loaded = loadSession(arg);
      if (!loaded) {
        push({ kind: "assistant", text: `sesi "${arg}" tidak ditemukan` });
        setInput("");
        return;
      }
      const restored = Array.isArray(loaded.messages) ? [...loaded.messages] : [];
      if (restored[0]?.role !== "system") restored.unshift({ role: "system", content: buildSystem(cwd) });
      convoRef.current = restored;
      sessionIdRef.current = loaded.id;
      checkpointsRef.current.reset(loaded.id);
      const turns = restored.filter((m) => m.role === "user").length;
      setMessages([
        ...messagesToBlocks(restored),
        { kind: "assistant", text: `sesi dimuat: ${loaded.id} (${turns} turn)` }
      ]);
      setStaticEpoch((e) => e + 1);
      setInput("");
      return;
    }
    if (text === "/checkpoints") {
      push({ kind: "assistant", text: checkpointsRef.current.formatList(cwd) });
      setInput("");
      return;
    }
    if (text === "/undo" || text.startsWith("/undo ")) {
      const ref = text.slice("/undo".length).trim() || null;
      const res = checkpointsRef.current.undo(ref, convoRef.current);
      if (!res.ok) {
        push({ kind: "assistant", text: res.reason });
      } else {
        setMessages([
          ...messagesToBlocks(convoRef.current),
          { kind: "assistant", text: formatUndoResult(res, cwd) }
        ]);
        setStaticEpoch((e) => e + 1);
        setUsageTick((t) => t + 1);
        if (convoRef.current.some((m) => m.role === "user")) {
          try {
            saveSession({ id: sessionIdRef.current, cwd, model: client.model, messages: convoRef.current });
          } catch {
          }
        }
      }
      setInput("");
      return;
    }
    if (text === "/stats" || text === "/cost") {
      push({ kind: "assistant", text: usageRef.current.formatSummary(convoRef.current, client.model) });
      setInput("");
      return;
    }
    if (text === "/compact" || text.startsWith("/compact ")) {
      const instruction = text.slice("/compact".length).trim();
      setInput("");
      setBusy(true);
      busyRef.current = true;
      try {
        const res = await compactMessages(client, convoRef.current, { instruction, onUsage });
        if (!res.compacted) {
          push({ kind: "assistant", text: res.reason });
        } else {
          const info = `konteks dipadatkan: ${res.beforeCount} \u2192 ${res.afterCount} pesan (~${formatTokenCount(res.beforeTokens)} \u2192 ~${formatTokenCount(res.afterTokens)} tok)`;
          setMessages([
            ...messagesToBlocks(convoRef.current),
            { kind: "assistant", text: info }
          ]);
          setStaticEpoch((e) => e + 1);
          setUsageTick((t) => t + 1);
          try {
            saveSession({ id: sessionIdRef.current, cwd, model: client.model, messages: convoRef.current });
          } catch {
          }
        }
      } catch (err) {
        push({ kind: "assistant", text: `gagal memadatkan: ${err.message}` });
      } finally {
        setBusy(false);
        busyRef.current = false;
      }
      return;
    }
    if (text === "/clear") {
      setMessages([]);
      setStaticEpoch((e) => e + 1);
      convoRef.current = [{ role: "system", content: buildSystem(cwd) }];
      sessionIdRef.current = createSessionId();
      checkpointsRef.current.reset(sessionIdRef.current);
      usageRef.current.reset();
      setUsageTick((t) => t + 1);
      setInput("");
      return;
    }
    setInput("");
    setBusy(true);
    busyRef.current = true;
    push({ kind: "user", text });
    const convo = convoRef.current;
    checkpointsRef.current.beginTurn(text, convo.length);
    convo.push({ role: "user", content: text });
    const confirm = (q) => {
      if (modeRef.current === "auto") {
        push({ kind: "tool", name: "confirm", args: { command: q }, result: "AUTO-APPROVED (auto mode)" });
        return Promise.resolve(true);
      }
      return new Promise((resolve) => setPending({ question: q, resolve }));
    };
    try {
      await mcpReadyRef.current;
      const mcp = mcpRef.current;
      const tools = [...TOOL_DEFS, ...mcp?.toolDefs() ?? []];
      for (let round = 0; round < MAX_TOOL_ROUNDS; round++) {
        resetLive();
        const onDelta = stream ? (t) => {
          liveRef.current += t;
          scheduleLive();
        } : void 0;
        const msg = await client.chat(convo, tools, { onDelta, onUsage });
        convo.push(msg);
        const streamedText = liveRef.current;
        resetLive();
        if (msg.content) push({ kind: "assistant", text: msg.content });
        else if (streamedText) push({ kind: "assistant", text: streamedText });
        if (!msg.tool_calls?.length) break;
        for (const call of msg.tool_calls) {
          let args = {};
          try {
            args = JSON.parse(call.function.arguments || "{}");
          } catch {
          }
          let result, error = false;
          try {
            result = await executeTool(call.function.name, args, {
              cwd,
              confirm,
              onBeforeWrite: (p) => checkpointsRef.current.captureFile(p),
              mcp,
              sandbox: sandboxRef.current
            });
          } catch (err) {
            result = err.message;
            error = true;
          }
          push({ kind: "tool", name: call.function.name, args, result, error });
          convo.push({ role: "tool", tool_call_id: call.id, content: String(result).slice(0, 4e4) });
        }
      }
      if (convo.some((m) => m.role === "user")) {
        try {
          saveSession({ id: sessionIdRef.current, cwd, model: client.model, messages: convo });
        } catch {
        }
      }
    } catch (err) {
      while (convo.length && convo.at(-1).role !== "user") convo.pop();
      if (convo.at(-1)?.role === "user") convo.pop();
      resetLive();
      push({ kind: "assistant", text: `error: ${err.message}` });
    } finally {
      checkpointsRef.current.commitTurn();
    }
    setBusy(false);
    busyRef.current = false;
  }, [input, cwd, push, stream, scheduleLive, resetLive, onUsage, client]);
  useInput((chars, key) => {
    if (!pending) return;
    if (/^y$/i.test(chars) || key.return) {
      pending.resolve(true);
      setPending(null);
    } else if (/^n$/i.test(chars) || key.escape) {
      pending.resolve(false);
      setPending(null);
    }
  }, { isActive: !!pending });
  useInput((chars, key) => {
    if (!modelPicker) return;
    const filtered = modelPicker.filter ? modelPicker.models.filter((m) => m.toLowerCase().includes(modelPicker.filter.toLowerCase())) : modelPicker.models;
    const idx = Math.min(modelPicker.index, Math.max(0, filtered.length - 1));
    const commitPick = (rawFilter) => {
      const f = rawFilter.trim();
      const list = f ? modelPicker.models.filter((m) => m.toLowerCase().includes(f.toLowerCase())) : modelPicker.models;
      let chosen = list[Math.min(modelPicker.index, Math.max(0, list.length - 1))];
      if (!chosen && f) {
        const byNum = Number.parseInt(f, 10);
        if (Number.isInteger(byNum) && String(byNum) === f && byNum >= 1 && byNum <= modelPicker.models.length) {
          chosen = modelPicker.models[byNum - 1];
        } else {
          chosen = f;
        }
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
  useInput((chars, key) => {
    if (key.escape) setNotice(false);
  }, { isActive: notice && !pending && !modelPicker });
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", height: "100%" }, /* @__PURE__ */ React.createElement(Static, { key: staticEpoch, items: [{ kind: "header" }, ...messages] }, (m, i) => m.kind === "header" ? /* @__PURE__ */ React.createElement(Header, { key: i, client, cwd }) : m.kind === "user" ? /* @__PURE__ */ React.createElement(UserBlock, { key: i, text: m.text }) : m.kind === "assistant" ? /* @__PURE__ */ React.createElement(AssistantBlock, { key: i, text: m.text }) : /* @__PURE__ */ React.createElement(ToolBlock, { key: i, ...m })), /* @__PURE__ */ React.createElement(Box, { flexDirection: "column" }, notice && /* @__PURE__ */ React.createElement(Notice, { onClose: () => setNotice(false) }), busy && (live ? /* @__PURE__ */ React.createElement(StreamingBlock, { text: live }) : /* @__PURE__ */ React.createElement(Spinner, { label: "thinking" })), pending && /* @__PURE__ */ React.createElement(ConfirmDialog, { question: pending.question }), modelPicker && /* @__PURE__ */ React.createElement(ModelPicker, { picker: modelPicker, activeModel: modelName }), /* @__PURE__ */ React.createElement(Box, { marginTop: 1, flexDirection: "column" }, /* @__PURE__ */ React.createElement(Text, { dimColor: true }, mode === "auto" ? "auto mode: edits & safe commands auto-approved (shift+tab to cycle)" : "confirm mode: ask before edits & risky commands (shift+tab to cycle)"), /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: busy ? "gray" : "cyan", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, { color: "cyan" }, "> "), input ? /* @__PURE__ */ React.createElement(Text, null, input) : /* @__PURE__ */ React.createElement(Text, { dimColor: true }, pending || modelPicker ? "pilih di dialog atas\u2026" : "Type a message\u2026"), /* @__PURE__ */ React.createElement(Text, { inverse: true }, " "), /* @__PURE__ */ React.createElement(
    TextInput,
    {
      value: input,
      onChange: setInput,
      onSubmit: submit,
      onCycleMode: cycleMode,
      disabled: !!pending || !!modelPicker
    }
  )), /* @__PURE__ */ React.createElement(Box, { justifyContent: "space-between" }, /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "? /help untuk shortcut"), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, /* @__PURE__ */ React.createElement(Text, { color: mode === "auto" ? "green" : "yellow" }, mode), sandbox ? /* @__PURE__ */ React.createElement(Text, { color: "cyan" }, " \xB7 sandbox") : null, " \xB7 ", shortModel(modelName), " \xB7 ", usageRef.current.formatFooter(convoRef.current), usageTick < 0 ? "" : "")))));
}
function Header({ client, cwd }) {
  return /* @__PURE__ */ React.createElement(Box, { marginBottom: 1 }, /* @__PURE__ */ React.createElement(Box, { flexDirection: "column" }, /* @__PURE__ */ React.createElement(Text, { color: "#61afef" }, "  \u2588\u2588\u2588\u2588\u2588\u2588  "), /* @__PURE__ */ React.createElement(Text, { color: "#c678dd" }, " \u2588\u2588    \u2588\u2588 "), /* @__PURE__ */ React.createElement(Text, { color: "#98c379" }, " \u2588\u2588\u2588\u2588\u2588\u2588\u2588\u2588 "), /* @__PURE__ */ React.createElement(Text, { color: "#e5c07b" }, " \u2588\u2588    \u2588\u2588 "), /* @__PURE__ */ React.createElement(Text, { color: "#56b6c2" }, " \u2588\u2588    \u2588\u2588 ")), /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginLeft: 2 }, /* @__PURE__ */ React.createElement(Text, { bold: true, color: "white" }, "agentcli ", /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "v", VERSION)), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, providerHost(client.baseURL), " \xB7 ", shortModel(client.model)), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, cwd)));
}
function Notice({ onClose }) {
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
    /* @__PURE__ */ React.createElement(Text, { dimColor: true }, "/help daftar perintah \xB7 /model ganti model \xB7 /skills skill \xB7 /resume lanjut sesi \xB7 /clear reset"),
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
function ToolBlock({ name, args, result, error }) {
  const summary = name === "run_bash" ? args.command : name === "write_file" || name === "edit_file" ? args.path : name === "skill" ? args.name : name === "web_fetch" ? args.url : name === "web_search" ? args.query : args.path ?? args.pattern ?? "";
  const label = error ? `\u2717 ${name}` : `\u2699 ${name}`;
  const color = error ? "red" : "yellow";
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1, paddingLeft: 2 }, /* @__PURE__ */ React.createElement(Text, { color }, label, " ", /* @__PURE__ */ React.createElement(Text, { dimColor: true }, summary)), result != null && /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "gray", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, { dimColor: true }, String(result).split("\n").slice(0, 8).join("\n"))));
}
function TextInput({ value, onChange, onSubmit, onCycleMode, disabled }) {
  useInput((data, key) => {
    if (key.ctrl && data === "c") {
      process.exit(0);
    }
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
export {
  App
};
