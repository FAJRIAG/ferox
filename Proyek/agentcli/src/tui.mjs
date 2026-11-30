// src/tui.jsx
import React, { useState, useCallback, useRef } from "react";
import { render, Box, Text, Static, useInput } from "ink";
import Spinner from "ink-spinner";

// src/tools.js
import { execSync } from "node:child_process";
import { readFileSync, writeFileSync, statSync, readdirSync } from "node:fs";
import path from "node:path";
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
      entries = readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const e of entries) {
      if (out.length >= maxFiles) return;
      const child = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) {
        if (!SKIP_DIRS.has(e.name) && !e.name.startsWith(".")) visit(path.join(dir, e.name), child);
      } else if (e.isFile()) {
        out.push(child);
      }
    }
  };
  visit(root, "");
  return out;
}
var RISKY = /\brm\s+-[rf]|mkfs|dd\s+if=|shutdown|reboot|:\(\)\{|chmod\s+-R\s+777\s+\/|git\s+push\s+--force|curl[^|]*\|\s*(ba)?sh/;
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
async function executeTool(name, args, { cwd, confirm }) {
  switch (name) {
    case "read_file": {
      const p = path.resolve(cwd, args.path);
      const stat = statSync(p);
      if (stat.size > 256 * 1024) return `[file too large: ${stat.size} bytes]`;
      return readFileSync(p, "utf8");
    }
    case "write_file": {
      const p = path.resolve(cwd, args.path);
      let old = null;
      try {
        old = readFileSync(p, "utf8");
      } catch {
      }
      if (old !== null && old === args.content) return `unchanged ${args.path} (content identical)`;
      if (old !== null) {
        const diff = diffText(old, args.content) ?? `(${old.split("\n").length} \u2192 ${args.content.split("\n").length} lines, too large for diff preview)`;
        if (!await confirm(`Overwrite ${args.path}?
${diff}`)) return "CANCELLED by user";
      }
      writeFileSync(p, args.content);
      return `wrote ${args.path} (${args.content.length} bytes)`;
    }
    case "list_dir": {
      const p = path.resolve(cwd, args.path);
      const entries = readdirSync(p, { withFileTypes: true });
      return entries.slice(0, 200).map((e) => `${e.isDirectory() ? "d" : "-"} ${e.name}`).join("\n") || "(empty)";
    }
    case "edit_file": {
      const p = path.resolve(cwd, args.path);
      const src = readFileSync(p, "utf8");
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
      writeFileSync(p, next);
      return `edited ${args.path} (${count} occurrence${count > 1 ? "s" : ""} replaced)`;
    }
    case "glob": {
      const base = path.resolve(cwd, args.path ?? ".");
      const re = globToRegex(args.pattern);
      const files = walkFiles(base);
      const hits = files.filter((f) => re.test(f));
      if (!hits.length) return "(no matches)";
      const shown = hits.slice(0, 200);
      return shown.join("\n") + (hits.length > shown.length ? `
(...${hits.length - shown.length} more)` : "");
    }
    case "grep": {
      const target = path.resolve(cwd, args.path ?? ".");
      const re = new RegExp(args.pattern);
      const stat = statSync(target);
      const files = stat.isFile() ? [target] : walkFiles(target);
      const nameRe = args.include ? globToRegex(args.include) : null;
      const lines = [];
      for (const f of files) {
        if (nameRe && !nameRe.test(path.basename(f))) continue;
        let content;
        try {
          content = readFileSync(path.resolve(target, f), "utf8");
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
    default:
      return `unknown tool: ${name}`;
  }
}

// src/prompt.js
import { readFileSync as readFileSync2, statSync as statSync2 } from "node:fs";
import path2 from "node:path";
var MAX_CONTEXT_BYTES = 12 * 1024;
var CONTEXT_FILES = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
var SYSTEM = `You are a CLI coding agent working in the user's project directory.
Be terse and concrete. Use tools to read files, list directories, and run commands
instead of guessing. Prefer the smallest correct change. After edits, summarize what
you changed and why. Never invent file contents \u2014 read before editing.`;
function loadProjectContext(cwd) {
  for (const name of CONTEXT_FILES) {
    const p = path2.join(cwd, name);
    try {
      if (statSync2(p).size > MAX_CONTEXT_BYTES) {
        return readFileSync2(p, "utf8").slice(0, MAX_CONTEXT_BYTES) + "\n[... truncated]";
      }
      return readFileSync2(p, "utf8");
    } catch {
    }
  }
  return "";
}
function buildSystem(cwd) {
  const ctx = loadProjectContext(cwd);
  return ctx ? `${SYSTEM}

Project context (AGENTS.md/CLAUDE.md/GEMINI.md), follow it when relevant:
${ctx}` : SYSTEM;
}

// src/tui.jsx
var SYSTEM_PROMPT = buildSystem(process.cwd());
var MAX_TOOL_ROUNDS = 25;
function App({ client, cwd, initialPrompt }) {
  const [messages, setMessages] = useState([]);
  const [busy, setBusy] = useState(false);
  const [input, setInput] = useState(initialPrompt ?? "");
  const busyRef = useRef(false);
  const push = useCallback((block) => setMessages((m) => [...m, block]), []);
  const submit = useCallback(async () => {
    const text = input.trim();
    if (!text || busyRef.current) return;
    if (text === "/exit" || text === "/quit") process.exit(0);
    if (text === "/clear") {
      setMessages([]);
      setInput("");
      return;
    }
    setInput("");
    setBusy(true);
    busyRef.current = true;
    push({ kind: "user", text });
    const convo = [{ role: "system", content: SYSTEM_PROMPT }, { role: "user", content: text }];
    const confirm = async (q) => {
      push({ kind: "tool", name: "confirm", args: { command: q }, result: "AUTO-APPROVED (TUI)" });
      return true;
    };
    try {
      for (let round = 0; round < MAX_TOOL_ROUNDS; round++) {
        const msg = await client.chat(convo, TOOL_DEFS);
        convo.push(msg);
        if (msg.content) push({ kind: "assistant", text: msg.content });
        if (!msg.tool_calls?.length) break;
        for (const call of msg.tool_calls) {
          let args = {};
          try {
            args = JSON.parse(call.function.arguments || "{}");
          } catch {
          }
          let result, error = false;
          try {
            result = await executeTool(call.function.name, args, { cwd, confirm });
          } catch (err) {
            result = err.message;
            error = true;
          }
          push({ kind: "tool", name: call.function.name, args, result, error });
          convo.push({ role: "tool", tool_call_id: call.id, content: String(result).slice(0, 4e4) });
        }
      }
    } catch (err) {
      push({ kind: "assistant", text: `error: ${err.message}` });
    }
    setBusy(false);
    busyRef.current = false;
  }, [input, cwd, push]);
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", height: "100%" }, /* @__PURE__ */ React.createElement(Static, { items: messages }, (m, i) => m.kind === "user" ? /* @__PURE__ */ React.createElement(UserBlock, { key: i, text: m.text }) : m.kind === "assistant" ? /* @__PURE__ */ React.createElement(AssistantBlock, { key: i, text: m.text }) : /* @__PURE__ */ React.createElement(ToolBlock, { key: i, ...m })), /* @__PURE__ */ React.createElement(Box, { marginTop: 1, flexDirection: "column" }, busy && /* @__PURE__ */ React.createElement(Spinner, { label: "thinking" }), /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: busy ? "gray" : "cyan", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, { color: "cyan" }, "\u276F "), /* @__PURE__ */ React.createElement(TextInput, { value: input, onChange: setInput, onSubmit: submit })), /* @__PURE__ */ React.createElement(Text, { dimColor: true }, " ", client.model, " \xB7 ", cwd, " \xB7 /clear reset \xB7 /exit quit")));
}
function UserBlock({ text }) {
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1 }, /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "cyan", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, { color: "cyan" }, "\u276F ", text)));
}
function AssistantBlock({ text }) {
  if (!text) return null;
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1 }, /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "green", paddingX: 1 }, /* @__PURE__ */ React.createElement(Text, null, text)));
}
function ToolBlock({ name, args, result, error }) {
  const summary = name === "run_bash" ? args.command : name === "write_file" ? args.path : args.path ?? "";
  const label = error ? `\u2717 ${name}` : `\u2699 ${name}`;
  const color = error ? "red" : "yellow";
  return /* @__PURE__ */ React.createElement(Box, { flexDirection: "column", marginBottom: 1, paddingLeft: 2 }, /* @__PURE__ */ React.createElement(Text, { color }, label, " ", /* @__PURE__ */ React.createElement(Text, { dimColor: true }, summary)), result != null && /* @__PURE__ */ React.createElement(Box, { borderStyle: "round", borderColor: "gray", paddingX: 1, marginTop: 0 }, /* @__PURE__ */ React.createElement(Text, { dimColor: true }, String(result).split("\n").slice(0, 8).join("\n"))));
}
function TextInput({ value, onChange, onSubmit }) {
  useInput((data, key) => {
    if (key.return) {
      onSubmit();
      return;
    }
    if (key.backspace || key.delete) {
      onChange(value.slice(0, -1));
      return;
    }
    if (key.upArrow || key.downArrow || key.tab || key.pageUp || key.pageDown || key.escape) return;
    if (key.ctrl && data === "c") {
      process.exit(0);
    }
    if (data) onChange(value + data);
  });
  return /* @__PURE__ */ React.createElement(Text, null, value);
}
export {
  App
};
