/**
 * Modul loop utama agentcli.
 *
 * Mengekspor dua entri yang berbagi logika "agent loop" yang sama:
 *   - runRepl()     mode REPL interaktif: loop readline, dukung /clear, /exit,
 *                   konfirmasi manual untuk perintah berisiko
 *   - runHeadless() eksekusi sekali jalan: satu prompt → loop tool → cetak jawaban → exit
 *
 * Agent loop-nya sendiri (for loop di dalam kedua fungsi) mengikuti protokol
 * tool-calling OpenAI:
 *   1. Kirim riwayat percakapan + definisi tool ke model
 *   2. Model balas teks murni (loop selesai) atau tool_calls
 *   3. Eksekusi tool_calls satu per satu, hasilnya di-append ke percakapan
 *      sebagai message role:"tool"
 *   4. Kembali ke langkah 1, sampai model kasih jawaban final atau mentok batas ronde
 *
 * Hasil tool dipotong seragam ke 40 ribu karakter: mencegah model membaca satu file
 * raksasa / menjalankan command dengan output ngebut, sehingga konteks membengkak
 * dan semua request berikutnya kelebihan panjang.
 */

/**
 * Batas jumlah model yang ditampilkan di picker /model.
 * Router seperti fajriag punya 2800+ model — render semuanya di terminal
 * tidak berguna dan memperlambat render. User tetap bisa filter dengan
 * `/model <kata kunci>` atau ketik ID manual dengan `/model <ID>`.
 */
const MAX_MODEL_LIST = 30;
import readline from 'node:readline/promises';
import { LLMClient } from './llm.js';
import { TOOL_DEFS, executeTool } from './tools.js';
import { buildSystem } from './prompt.js';
import { discoverSkills, loadSkill } from './skills.js';
import {
  createSessionId,
  saveSession,
  listSessions,
  loadSession,
  formatSessions,
} from './session.js';
import { UsageTracker, compactMessages, formatTokenCount } from './usage.js';
import { CheckpointStore, formatUndoResult } from './checkpoint.js';
import { McpManager } from './mcp.js';
import { formatSandboxStatus } from './sandbox.js';

/**
 * Batas maksimum ronde tool loop.
 * Berjaga dari dua hal: model terjebak loop "panggil tool → lihat hasil → panggil lagi"
 * dan pembakaran biaya tak terkendali kalau router bermasalah.
 * 25 ronde cukup untuk mayoritas tugas operasi file.
 */
const MAX_TOOL_ROUNDS = 25;

// Pembungkus ANSI escape. Mode TUI tidak pakai ini (Ink mengatur warna sendiri),
// hanya untuk output teks murni.
const dim = (s) => `\x1b[2m${s}\x1b[0m`;
const cyan = (s) => `\x1b[36m${s}\x1b[0m`;
const yellow = (s) => `\x1b[33m${s}\x1b[0m`;
const green = (s) => `\x1b[32m${s}\x1b[0m`;
const red = (s) => `\x1b[31m${s}\x1b[0m`;

/**
 * Mode REPL interaktif.
 *
 * @param {LLMClient} client - klien LLM yang sudah terkonfigurasi
 * @param {string} cwd       - direktori kerja eksekusi tool (direktori saat user menjalankan agentcli)
 * @param {object} [opts]
 * @param {boolean} [opts.noStream] - true = jangan pakai SSE, tunggu jawaban penuh
 *                                    (untuk provider yang belum mendukung stream)
 * @param {string|boolean|null} [opts.resume] - true = sesi terbaru, string = ref sesi untuk dilanjutkan
 */
export async function runRepl(client, cwd, { noStream = false, resume = null, sandbox: initialSandbox = false } = {}) {
  // Pakai async iterator readline (bukan rl.question + race close): saat stdin
  // berupa pipe multi-baris dan EOF datang ketika client.chat() masih berjalan,
  // baris-baris yang sudah masuk buffer tetap terdrain berurutan, lalu selesai bersih.
  const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
  let rlClosed = false;
  rl.once('close', () => { rlClosed = true; });
  const lines = rl[Symbol.asyncIterator]();
  /** Tanya satu baris; null berarti stdin habis setelah semua buffer terbaca. */
  const ask = async (q) => {
    if (!rlClosed) {
      rl.setPrompt(q);
      rl.prompt(true);
    }
    try {
      const { value, done } = await lines.next();
      return done ? null : value;
    } catch {
      return null;
    }
  };
  let sessionId = createSessionId();
  const messages = [{ role: 'system', content: buildSystem(cwd) }];
  const usage = new UsageTracker();
  const onUsage = (u) => usage.record(u, client.model);
  const checkpoints = new CheckpointStore(sessionId);
  const mcp = await McpManager.create(cwd);
  const allTools = () => [...TOOL_DEFS, ...mcp.toolDefs()];
  let sandbox = Boolean(initialSandbox);

  const applySession = (loaded) => {
    const restored = Array.isArray(loaded.messages) ? [...loaded.messages] : [];
    if (restored[0]?.role !== 'system') {
      restored.unshift({ role: 'system', content: buildSystem(cwd) });
    }
    messages.splice(0, messages.length, ...restored);
    sessionId = loaded.id;
    checkpoints.reset(sessionId);
    const turns = messages.filter((m) => m.role === 'user').length;
    console.log(green(`sesi dimuat: ${sessionId} (${turns} turn)`));
  };

  if (resume) {
    const ref = resume === true ? '1' : resume;
    const loaded = loadSession(ref);
    if (loaded) applySession(loaded);
    else console.log(yellow(`sesi "${ref}" tidak ditemukan — mulai sesi baru`));
  }

  /**
   * Callback konfirmasi perintah berisiko (diteruskan ke executeTool).
   * Mode REPL langsung tanya user di terminal; jawaban y/Y berarti izinkan,
   * selain itu dibatalkan.
   */
  const confirm = (q) => ask(yellow(`\n? ${q} (y/N) `)).then((a) => /^y/i.test((a ?? '').trim()));

  console.log(dim(`agent ${client.model} @ ${client.baseURL} — cwd ${cwd}`));
  if (mcp.toolDefs().length) {
    console.log(dim(`mcp: ${mcp.clients.size} server aktif, ${mcp.toolDefs().length} tool`));
  }
  console.log(dim('type your request; /clear reset context, /exit quit\n'));

  try {
  for (;;) {
    let input = await ask(cyan('you> '));
    if (input === null) {
      console.log(dim('\nstdin ditutup'));
      return;
    }
    if (!input.trim()) continue;
    if (input === '/model' || input.startsWith('/model ')) {
      await handleModelCommand(client, ask, input.slice('/model'.length).trim());
      continue;
    }
    if (input === '/skills' || input.startsWith('/skills ')) {
      // Daftar ringkas selalu murah; isi penuh hanya dicetak saat diminta.
      // Model sendiri memuat skill lewat tool `skill` (katalog ada di system prompt),
      // perintah ini untuk user yang ingin melihat/mengaudit isinya.
      const arg = input.slice('/skills'.length).trim();
      const skills = discoverSkills(cwd);
      if (!arg) {
        if (!skills.length) {
          console.log(dim('belum ada skill — buat skills/<nama>/SKILL.md (proyek) atau ~/.config/agentcli/skills/<nama>/SKILL.md (global)'));
        } else {
          for (const s of skills) {
            console.log(`  ${cyan(s.name)} — ${s.description}`);
            console.log(dim(`    ${s.source}`));
          }
          console.log(dim('muat isi penuh: /skills <nama>'));
        }
        continue;
      }
      const body = loadSkill(cwd, arg);
      if (body) console.log(body.trim());
      else console.log(red(`skill "${arg}" tidak ditemukan`) + dim(` (tersedia: ${skills.map((s) => s.name).join(', ') || 'tidak ada'})`));
      continue;
    }
    if (input === '/sessions') {
      console.log(formatSessions(listSessions()));
      continue;
    }
    if (input === '/resume' || input.startsWith('/resume ')) {
      let ref = input.slice('/resume'.length).trim();
      if (!ref) {
        const sessions = listSessions();
        console.log(formatSessions(sessions));
        if (!sessions.length) continue;
        const pick = await ask(yellow('pilih nomor/id sesi (enter=batal): '));
        ref = (pick ?? '').trim();
        if (!ref) { console.log(dim('dibatalkan')); continue; }
      }
      const loaded = loadSession(ref);
      if (loaded) applySession(loaded);
      else console.log(red(`sesi "${ref}" tidak ditemukan`));
      continue;
    }
    if (input === '/stats' || input === '/cost') {
      console.log(usage.formatSummary(messages, client.model));
      continue;
    }
    if (input === '/compact' || input.startsWith('/compact ')) {
      const instruction = input.slice('/compact'.length).trim();
      try {
        const res = await compactMessages(client, messages, { instruction, onUsage });
        if (!res.compacted) {
          console.log(dim(res.reason));
        } else {
          console.log(green(
            `konteks dipadatkan: ${res.beforeCount} → ${res.afterCount} pesan ` +
            `(~${formatTokenCount(res.beforeTokens)} → ~${formatTokenCount(res.afterTokens)} tok)`,
          ));
          try { saveSession({ id: sessionId, cwd, model: client.model, messages }); } catch { /* non-fatal */ }
        }
      } catch (err) {
        console.log(red(`gagal memadatkan: ${err.message}`));
      }
      continue;
    }
    if (input === '/checkpoints') {
      console.log(checkpoints.formatList(cwd));
      continue;
    }
    if (input === '/undo' || input.startsWith('/undo ')) {
      const ref = input.slice('/undo'.length).trim() || null;
      const res = checkpoints.undo(ref, messages);
      console.log(res.ok ? green(formatUndoResult(res, cwd)) : yellow(res.reason));
      if (res.ok && messages.some((m) => m.role === 'user')) {
        try { saveSession({ id: sessionId, cwd, model: client.model, messages }); } catch { /* non-fatal */ }
      }
      continue;
    }
    if (input === '/mcp' || input.startsWith('/mcp ')) {
      const arg = input.slice('/mcp'.length).trim();
      if (arg === 'reload') {
        await mcp.reload();
        console.log(green('MCP dimuat ulang'));
      }
      console.log(mcp.formatStatus());
      continue;
    }
    if (input === '/sandbox' || input.startsWith('/sandbox ')) {
      const arg = input.slice('/sandbox'.length).trim().toLowerCase();
      if (arg === 'on' || arg === '1' || arg === 'true') sandbox = true;
      else if (arg === 'off' || arg === '0' || arg === 'false') sandbox = false;
      console.log(formatSandboxStatus(sandbox));
      continue;
    }
    if (input === '/help') {
      console.log([
        'perintah:',
        '  /help            tampilkan bantuan ini',
        '  /model [f|ID]    daftar/pilih/ganti model (mis. /model gpt)',
        '  /skills [nama]   daftar skill, atau tampilkan isi satu skill',
        '  /mcp [reload]    status server MCP & daftar tool eksternal',
        '  /sandbox [on|off] status/toggle mode sandbox untuk run_bash',
        '  /sessions        daftar sesi tersimpan',
        '  /resume [no|id]  lanjutkan sesi sebelumnya',
        '  /checkpoints     daftar checkpoint file yang bisa di-undo',
        '  /undo [no]       kembalikan file & percakapan ke sebelum checkpoint',
        '  /stats (/cost)   statistik token & estimasi biaya sesi',
        '  /compact [fokus] padatkan riwayat percakapan lama menjadi ringkasan',
        '  /clear           reset riwayat percakapan (mulai sesi baru)',
        '  /exit            keluar',
        'tools: read_file, write_file, edit_file, list_dir, glob, grep, run_bash, skill, web_fetch, web_search',
        'project context: AGENTS.md / CLAUDE.md / GEMINI.md di cwd dimuat otomatis',
        'skills: skills/<nama>/SKILL.md (proyek) atau ~/.config/agentcli/skills/ (global)',
      ].join('\n'));
      continue;
    }
    if (input === '/clear') {
      // Reset ke system prompt awal + ID sesi baru supaya sesi lama tetap aman.
      messages.length = 0;
      messages.push({ role: 'system', content: buildSystem(cwd) });
      sessionId = createSessionId();
      checkpoints.reset(sessionId);
      usage.reset();
      console.log(dim('konteks di-reset'));
      continue;
    }
    if (input === '/exit' || input === '/quit') {
      // Tutup readline lalu return: process.exit() bisa memotong stdout yang
      // masih ter-buffer saat output dipipe (mis. `agentcli | tee log`).
      rl.close();
      return;
    }

    checkpoints.beginTurn(input, messages.length);
    messages.push({ role: 'user', content: input });

    try {
      // Agent loop untuk satu input user. Kondisi selesai normal:
      // model mengembalikan message tanpa tool_calls.
      for (let round = 0; round < MAX_TOOL_ROUNDS; round++) {
        // Streaming: delta content dicetak live begitu datang (ala Gemini CLI).
        // streamed menandai "prefix agent> sudah dicetak" agar penutup baris
        // dan fallback print non-stream tidak dobel.
        let streamed = false;
        const onDelta = noStream ? undefined : (t) => {
          if (!streamed) { process.stdout.write(green('agent> ')); streamed = true; }
          process.stdout.write(t);
        };
        const msg = await client.chat(messages, allTools(), { onDelta, onUsage });
        messages.push(msg);

        if (streamed) process.stdout.write('\n');
        // Model bisa mengembalikan content + tool_calls sekaligus
        // (jelaskan dulu baru panggil tool), teksnya di-print duluan.
        else if (msg.content) process.stdout.write(green('agent> ') + msg.content + '\n');

        if (!msg.tool_calls?.length) break;

        for (const call of msg.tool_calls) {
          const name = call.function.name;
          let args = {};
          // arguments berupa string JSON; sesekali model menghasilkan JSON tidak valid —
          // kalau parse gagal dianggap parameter kosong, biarkan lapisan tool
          // mengembalikan error yang terbaca, jangan sampai seluruh proses crash.
          try { args = JSON.parse(call.function.arguments || '{}'); } catch { /* empty */ }

          // Ringkasan status: run_bash menampilkan command-nya,
          // tool file menampilkan path, sisanya dikosongkan.
          const showArgs = name === 'run_bash' ? args.command
            : name === 'write_file' ? args.path
            : name === 'skill' ? args.name
            : name === 'web_fetch' ? args.url
            : name === 'web_search' ? args.query
            : args.path ?? '';
          console.log(dim(`  ⚙ ${name} ${showArgs}`));

          let result;
          try {
            result = await executeTool(name, args, {
              cwd,
              confirm,
              onBeforeWrite: (p) => checkpoints.captureFile(p),
              mcp,
              sandbox,
            });
          } catch (err) {
            // Tool melempar error (file tidak ada dll) → pesan error dikembalikan
            // ke model sebagai hasil tool, biarkan dia bisa mengoreksi diri sendiri
            // (mis. baca ulang dengan path lain), jangan langsung mematikan sesi.
            result = `ERROR: ${err.message}`;
            console.log(red(`  ✗ ${err.message}`));
          }
          messages.push({ role: 'tool', tool_call_id: call.id, content: String(result).slice(0, 40_000) });
        }
      }
      // Auto-save tiap selesai giliran supaya bisa di-`/resume` kalau keluar / crash.
      if (messages.some((m) => m.role === 'user')) {
        try { saveSession({ id: sessionId, cwd, model: client.model, messages }); } catch { /* non-fatal */ }
      }
    } catch (err) {
      // Error network, error API dll: buang seluruh turn yang menggantung
      // agar array messages tetap valid secara protokol.
      console.log(red(`error: ${err.message}`));
      while (messages.length && messages.at(-1).role !== 'user') messages.pop();
      if (messages.at(-1)?.role === 'user') messages.pop();
    } finally {
      checkpoints.commitTurn();
    }
  }
  } finally {
    mcp.closeAll();
    rl.close();
  }
}

/**
 * Handler perintah /model di REPL.
 *
 * Tiga bentuk pemakaian:
 *   /model            → tampilkan daftar model (maks. MAX_MODEL_LIST) bernomor,
 *                       user pilih dengan mengetik nomornya
 *   /model <filter>   → tampilkan daftar yang terfilter substring, pilih via nomor
 *   /model <ID>       → kalau argumen BUKAN nomor pilihan, anggap sebagai ID model
 *                       langsung (mis. /model gpt-4o atau /model gemini/gemini-2.5-pro)
 *
 * Pemisahan argumen nomor vs ID: kalau argumen murni angka dan ada di rentang
 * daftar yang ditampilkan → nomor pilihan; selain itu → ID model literal.
 *
 * @param {LLMClient} client  - klien aktif (model di-mutasi lewat switchModel)
 * @param {Function}  ask     - fungsi tanya satu baris (null = stdin ditutup)
 * @param {string}    arg     - argumen setelah "/model " (bisa kosong)
 */
async function handleModelCommand(client, ask, arg) {
  // 1. Ambil daftar model. Kalau argumen kosong ATAU tidak cocok dengan ID mana pun,
  //    tampilkan picker. Kalau provider tidak mendukung /models, user masih bisa
  //    ketik ID manual — error tidak boleh mematikan sesi.
  let models = [];
  try {
    models = await fetchModels(client, arg || undefined);
  } catch (err) {
    console.log(red(`${err.message}`));
    console.log(dim('ketik manual: /model <model-id>'));
    if (!arg) return;
  }

  // 2. Argumen diberikan dan provider mendukung /models:
  //    kalau argumen persis cocok dengan satu ID → langsung ganti tanpa picker.
  if (arg) {
    const exact = models.find((m) => m === arg);
    if (exact || !models.length) {
      switchModel(client, arg);
      console.log(green(`model diganti → ${arg}`));
      return;
    }
    // Bukan exact match dan bukan murni angka → perlakukan sebagai filter baru
    // dan tampilkan hasilnya; user pilih lewat nomor.
  }

  // 3. Tampilkan daftar bernomor.
  if (!models.length) {
    console.log(yellow('tidak ada model yang cocok'));
    return;
  }
  console.log(dim(`model tersedia (filter: "${arg || "semua"}", ${models.length} ditampilkan):`));
  models.forEach((m, i) => console.log(`  ${cyan(String(i + 1).padStart(2))}. ${m}`));

  // 4. Minta pilihan. Kosong = batal; nomor valid = ganti model; teks lain =
  //    anggap user mengetik ID model langsung.
  const pick = await ask(yellow('pilih nomor (enter=batal, atau ketik model-id): '));
  const trimmed = (pick ?? '').trim();
  if (!trimmed) { console.log(dim('dibatalkan')); return; }

  const idx = parseInt(trimmed, 10);
  if (Number.isInteger(idx) && idx >= 1 && idx <= models.length) {
    switchModel(client, models[idx - 1]);
    console.log(green(`model diganti → ${models[idx - 1]}`));
  } else {
    // Bukan nomor → ID literal. Tidak divalidasi terhadap daftar: router bisa
    // menerima ID yang tidak ter-listing (mis. alias baru).
    switchModel(client, trimmed);
    console.log(green(`model diganti → ${trimmed}`));
  }
}

/**
 * Mode headless sekali jalan (setara `claude -p` / `gemini -p`).
 *
 * Perbedaan dengan REPL:
 *   - Tidak ada readline: callback konfirmasi tidak akan blocking menunggu input,
 *     perintah berisiko default di-skip (kecuali --yes)
 *   - Log eksekusi tool ke stderr, jawaban final ke stdout,
 *     memudahkan pipe di hilir untuk hanya menerima jawaban
 *   - Setelah selesai satu prompt langsung return, exit code ditentukan pemanggil (main.js)
 *
 * @param {LLMClient} client      - klien LLM
 * @param {string} cwd            - direktori kerja eksekusi tool
 * @param {string} prompt         - prompt lengkap dari user
 * @param {object} opts
 * @param {boolean} [opts.yes]    - true = izinkan semua perintah berisiko otomatis (skenario CI)
 * @param {boolean} [opts.noStream] - true = jangan pakai SSE, tunggu jawaban penuh
 */
export async function runHeadless(client, cwd, prompt, { yes = false, noStream = false, sandbox = false } = {}) {
  const messages = [{ role: 'system', content: buildSystem(cwd) }, { role: 'user', content: prompt }];
  const mcp = await McpManager.create(cwd);
  const tools = [...TOOL_DEFS, ...mcp.toolDefs()];

  /**
   * Strategi konfirmasi di mode headless:
   *   - Tanpa --yes: tidak dieksekusi, stderr memberi tahu alasannya, tool menerima
   *     "CANCELLED by user", model akan menyesuaikan rencananya
   *     (mis. ganti ke perintah yang tidak destruktif)
   *   - Dengan --yes: izinkan tanpa syarat — pemanggil bertanggung jawab atas risikonya
   */
  const confirm = (q) => {
    if (!yes) {
      console.error(yellow(`SKIPPED (needs --yes): ${q.replace(/\n/g, ' ')}`));
      return Promise.resolve(false);
    }
    return Promise.resolve(true);
  };

  try {
  for (let round = 0; round < MAX_TOOL_ROUNDS; round++) {
    // Streaming ke stdout: jawaban final mengalir live, log tool tetap ke stderr.
    let streamed = false;
    const onDelta = noStream ? undefined : (t) => { streamed = true; process.stdout.write(t); };
    const msg = await client.chat(messages, tools, { onDelta });
    messages.push(msg);

    // Tidak ada tool call = jawaban final. Di mode streaming teksnya sudah
    // tercetak incremental, tinggal tutup baris; mode non-streaming print
    // sekaligus di sini.
    if (!msg.tool_calls?.length) {
      if (streamed) process.stdout.write('\n');
      else if (msg.content) console.log(msg.content);
      return;
    }
    if (streamed) process.stdout.write('\n');

    for (const call of msg.tool_calls) {
      const name = call.function.name;
      let args = {};
      try { args = JSON.parse(call.function.arguments || '{}'); } catch { /* empty */ }

      // Logika ringkasan sama dengan REPL, tapi ke stderr,
      // agar tidak mencemari output jawaban bersih di stdout.
      const showArgs = name === 'run_bash' ? args.command
        : name === 'write_file' ? args.path
        : name === 'skill' ? args.name
        : name === 'web_fetch' ? args.url
        : name === 'web_search' ? args.query
        : args.path ?? '';
      console.error(dim(`  ⚙ ${name} ${showArgs}`));

      let result;
      try {
        result = await executeTool(name, args, { cwd, confirm, mcp, sandbox });
      } catch (err) {
        result = `ERROR: ${err.message}`;
      }
      messages.push({ role: 'tool', tool_call_id: call.id, content: String(result).slice(0, 40_000) });
    }
  }
  // Sudah mentok MAX_TOOL_ROUNDS tapi belum konvergen: beri tahu secara eksplisit,
  // jangan diam-diam terpotong — bisa jadi tugas terlalu rumit atau model berputar-putar.
  console.error(red(`stopped after ${MAX_TOOL_ROUNDS} tool rounds`));
  } finally {
    mcp.closeAll();
  }
}

/**
 * Daftar model dari endpoint /v1/models provider.
 *
 * Dipakai oleh /model di REPL maupun TUI. Error DILEMPAR bukan ditelan:
 * pemanggil yang memutuskan strategi fallback (REPL: tampilkan pesan + tetap
 * bisa ketik manual; headless: tidak relevan karena tak ada picker).
 *
 * @param {LLMClient} client - klien aktif (baseURL + apiKey dipakai dari sini)
 * @param {string} [filter]  - substring case-insensitive untuk memfilter ID model
 * @returns {Promise<string[]>} daftar ID model (maks. MAX_MODEL_LIST, hasil unik & terurut)
 * @throws {Error} network gagal, endpoint tidak mendukung /models, atau respons tak valid
 */
export async function fetchModels(client, filter) {
  const res = await fetch(`${client.baseURL}/models`, {
    headers: client.headers?.() ?? { 'content-type': 'application/json' },
  });
  if (!res.ok) {
    throw new Error(`GET /models ${res.status}: (provider mungkin tidak mendukung listing model)`);
  }
  const data = await res.json();
  // Format OpenAI: { data: [{ id }, ...] }. Beberapa provider pakai array langsung —
  // dukung keduanya biar tetap "universal".
  const items = Array.isArray(data) ? data : data.data;
  if (!Array.isArray(items)) throw new Error('Unexpected /models response shape');

  let ids = items.map((m) => m.id).filter(Boolean);
  if (filter) {
    const f = filter.toLowerCase();
    ids = ids.filter((id) => id.toLowerCase().includes(f));
  }
  // Unik + urut A-Z: daftar dari router sering berisi duplikat / urutan tak stabil,
  // konsisten memudahkan user mencari.
  return [...new Set(ids)].sort().slice(0, MAX_MODEL_LIST);
}

/**
 * Ganti model pada klien aktif (mutasi in-place).
 *
 * Sengaja mutasi objek yang sama, bukan membuat LLMClient baru:
 * REPL/TUI memegang referensi client di banyak closure (submit, confirm, dsb.) —
 * membuat objek baru berarti harus men-propagasi referensi ke semua closure.
 * Dengan mutasi, semua closure otomatis pakai model baru pada request berikutnya.
 *
 * @param {LLMClient} client - klien aktif, field model-nya diubah
 * @param {string} model     - ID model baru
 */
export function switchModel(client, model) {
  client.model = model;
}
