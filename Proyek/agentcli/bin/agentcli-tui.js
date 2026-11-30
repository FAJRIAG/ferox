#!/usr/bin/env node
/**
 * agentcli-tui — entri TUI (antarmuka gaya OpenCode).
 *
 * Hubungan dengan agentcli (entri default):
 *   - Entri ini memprioritaskan render Ink TUI (blok pesan berborder, spinner,
 *     kotak input gambar sendiri)
 *   - stdin bukan TTY (pipe, CI, sandbox tanpa terminal) → fallback otomatis
 *     ke REPL readline murni — karena raw mode Ink bergantung pada TTY,
 *     render langsung di environment non-TTY akan melempar error
 *     "Raw mode is not supported"
 *
 * Mode headless sekali jalan pakai entri utama: agentcli -p "prompt"
 *
 * Setelah mengubah src/tui.jsx wajib `npm run build` untuk regenerate src/tui.mjs.
 */
import React from 'react';
import { render } from 'ink';
import { App } from '../src/tui.mjs';
import { runRepl } from '../src/repl.js';

const args = process.argv.slice(2);

/**
 * Baca nilai flag, kompatibel dua garis (--provider) dan satu garis (-p).
 * Nilai diambil dari parameter setelah flag.
 */
function flag(name) {
  for (const pre of ['--', '-']) {
    const i = args.indexOf(pre + name);
    if (i >= 0) return args[i + 1];
  }
  return undefined;
}

function optionalFlag(name) {
  for (const pre of ['--', '-']) {
    const i = args.indexOf(pre + name);
    if (i >= 0) {
      const next = args[i + 1];
      return next && !next.startsWith('-') ? next : true;
    }
  }
  return null;
}

// Prioritas provider: flag command line > environment variable > default hardcoded
const providerName = flag('provider') ?? process.env.AGENT_PROVIDER ?? 'fajriag';
const model = flag('model');
const apiKey = flag('api-key');
const baseURL = flag('base-url');
// Prompt awal: diisi ke kotak input TAPI tidak auto-submit, biar user bisa
// cek / tambah dulu sebelum enter sendiri
const initialPrompt = flag('p') ?? flag('prompt');
const resume = optionalFlag('resume') ?? optionalFlag('r');
const sandbox = args.includes('--sandbox') || process.env.AGENTCLI_SANDBOX === '1';

try {
  const { resolveProvider } = await import('../src/providers.js');
  const { LLMClient } = await import('../src/llm.js');
  const cfg = resolveProvider(providerName, { model, apiKey, baseURL });
  const client = new LLMClient(cfg);

  if (process.stdin.isTTY) {
    // Ada terminal beneran: render TUI. waitUntilExit resolve setelah user
    // Ctrl+C atau /exit.
    const { waitUntilExit } = render(React.createElement(App, {
      client, cwd: process.cwd(), initialPrompt,
      // Provider tanpa dukungan SSE: matikan streaming (--no-stream).
      stream: !args.includes('--no-stream'),
      resume,
      sandbox,
    }), { exitOnCtrlC: true });
    await waitUntilExit;
  } else {
    // Non-TTY (pipe/CI/sandbox): fallback ke REPL teks murni, fungsi setara tanpa UI.
    await runRepl(client, process.cwd(), { noStream: args.includes('--no-stream'), resume, sandbox });
  }
} catch (err) {
  console.error(`\x1b[31m${err.message}\x1b[0m`);
  process.exit(1);
}
