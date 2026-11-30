/**
 * agentcli — entri utama default (mode REPL interaktif / mode headless sekali jalan).
 *
 * Tanggung jawab:
 *   1. Parsing argumen command line (--provider / --model / --api-key / --base-url / -p / --yes)
 *   2. Resolusi nama provider menjadi triplet baseURL + apiKey + model
 *   3. Routing berdasarkan ada/tidaknya flag `-p`:
 *      - Ada -p  → runHeadless(): eksekusi prompt sekali → loop tool → cetak jawaban → exit
 *      - Tidak   → runRepl(): loop interaktif, percakapan multi-turn, /clear reset konteks, /exit keluar
 *
 * Perbedaan dengan agentcli-tui:
 *   - Entri ini antarmuka teks murni (readline), bisa jalan di environment apa pun
 *     (pipe, CI, sandbox tanpa terminal)
 *   - agentcli-tui mendeteksi TTY: pakai terminal → render Ink TUI,
 *     bukan terminal → fallback ke REPL di entri ini
 *
 * Konvensi environment variable:
 *   - API key tiap provider dibaca dari env var tetap (mis. OPENAI_API_KEY),
 *     bisa juga dioverride pakai --api-key — memudahkan ganti akun/router di mesin yang sama
 *   - AGENT_PROVIDER bisa diset sebagai provider default, biar tidak perlu --provider tiap kali
 *
 * Pemilihan antarmuka (ala Gemini CLI):
 *   - `-p "prompt"`      → headless: eksekusi sekali → jawaban → exit (untuk script/pipe,
 *                          tetap headless walau dijalankan di terminal interaktif)
 *   - stdin TTY          → TUI Ink (kotak pesan, spinner, status bar)
 *   - non-TTY / --repl   → REPL readline teks murni (pipe, CI, sandbox tanpa terminal)
 */
import { runRepl, runHeadless } from '../src/repl.js';
import { resolveProvider, PROVIDERS } from '../src/providers.js';
import { LLMClient } from '../src/llm.js';

/** Argumen command line mentah (setelah dibuang node executable dan path script). */
const args = process.argv.slice(2);

/**
 * Baca nilai sebuah flag. Mendukung dua garis (--provider) dan satu garis (-p),
 * nilainya diambil dari parameter setelah flag (tidak mendukung format --flag=value —
 * jumlah argumen masih sedikit, tidak worth it menambah library parser).
 *
 * @param {string} name - nama flag tanpa garis, mis. 'provider', 'p'
 * @returns {string|undefined} nilai flag; undefined kalau tidak diberikan
 */
function flag(name) {
  for (const pre of ['--', '-']) {
    const i = args.indexOf(pre + name);
    if (i >= 0) return args[i + 1];
  }
  return undefined;
}

/**
 * Flag dengan nilai opsional (mis. `--resume` = sesi terbaru, `--resume 2` = sesi #2).
 *
 * @param {string} name
 * @returns {string|boolean|null}
 */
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
// (fajriag adalah router milik proyek ini sendiri)
const providerName = flag('provider') ?? process.env.AGENT_PROVIDER ?? 'fajriag';
const model = flag('model');          // override model default bawaan provider
const apiKey = flag('api-key');       // key eksplisit, diprioritaskan di atas env var
const baseURL = flag('base-url');     // override endpoint bawaan provider (ganti router/gateway sendiri)
const prompt = flag('p') ?? flag('prompt'); // kalau ada → masuk mode headless
// Mode headless tidak ada konfirmasi manual, --yes artinya "izinkan semua perintah berisiko".
// Tanpa --yes, perintah berisiko di-skip (tidak dieksekusi) + pesan alasan ke stderr.
const yes = args.includes('--yes') || args.includes('-y');
// Provider yang belum mendukung SSE (stream:true) bisa dimatikan streaming-nya;
// tanpa pilihan ini agent diam saja sampai jawaban penuh tiba.
const noStream = args.includes('--no-stream');
// Paksa REPL teks murni walau stdin adalah TTY (mis. terminal minimal / rekam sesi).
const forceRepl = args.includes('--repl');
// Lanjutkan sesi sebelumnya (`--resume` = terbaru, `--resume <no|id>` = sesi tertentu).
const resume = optionalFlag('resume') ?? optionalFlag('r');
// Mode sandbox untuk `run_bash` (isolasi tulis di cwd + bersihkan env rahasia).
const sandbox = args.includes('--sandbox') || process.env.AGENTCLI_SANDBOX === '1';

try {
  // Resolusi nama provider jadi objek config seragam { name, baseURL, apiKey, model }.
  // Nama provider tidak dikenal atau API key hilang → throw di sini, ditangkap catch bawah.
  const cfg = resolveProvider(providerName, { model, apiKey, baseURL });
  const client = new LLMClient(cfg);

  if (prompt !== undefined) {
    // Headless: jawaban ke stdout, log eksekusi tool ke stderr,
    // jadi `agentcli -p "..." 2>/dev/null | jq .` hanya menerima jawaban bersih.
    await runHeadless(client, process.cwd(), prompt, { yes, noStream, sandbox });
  } else if (process.stdin.isTTY && !forceRepl) {
    // Terminal interaktif → TUI Ink (ala Gemini CLI). Dynamic import agar jalur
    // headless/REPL tidak perlu memuat ink + react sama sekali.
    const [{ default: React }, { render }, { App }] = await Promise.all([
      import('react'),
      import('ink'),
      import('./tui.mjs'),
    ]);
    const { waitUntilExit } = render(
      React.createElement(App, { client, cwd: process.cwd(), stream: !noStream, resume, sandbox }),
      { exitOnCtrlC: true },
    );
    await waitUntilExit;
  } else {
    // Pipe/CI/sandbox (atau --repl): REPL readline teks murni, fungsi setara.
    await runRepl(client, process.cwd(), { noStream, resume, sandbox });
  }
} catch (err) {
  // Semua error yang bisa diprediksi (nama provider salah, key hilang, network gagal)
  // dikumpulkan di sini: print error merah + daftar provider yang tersedia + petunjuk usage,
  // exit code 1 supaya script bisa mendeteksi kegagalan.
  console.error(`\x1b[31m${err.message}\x1b[0m`);
  console.error(`providers: ${Object.keys(PROVIDERS).join(', ')}`);
  console.error('usage: agentcli [--provider p] [--model m] [-p "prompt" | TUI/REPL] [--yes] [--no-stream] [--repl] [--resume [id]] [--sandbox]');
  process.exit(1);
}
