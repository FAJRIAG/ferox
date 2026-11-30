/**
 * Kode sumber modul TUI (JSX).
 *
 * ⚠ File ini TIDAK langsung dieksekusi Node — Node native tidak mendukung JSX.
 * Rantai build: tui.jsx --esbuild--> tui.mjs --import--> bin/agentcli-tui.js
 * Setelah mengubah file ini, WAJIB jalankan `npm run build` untuk regenerate tui.mjs.
 *
 * Struktur antarmuka (gaya OpenCode):
 *   ┌ Area Static (riwayat pesan, hanya append tidak redraw, ramah performa) ────┐
 *   │ ❯ input user           — blok border rounded cyan                         │
 *   │ balasan assistant      — blok border rounded hijau                         │
 *   │ ⚙ tool_name parameter  — baris tool call + kotak ringkasan hasil abu-abu   │
 *   └────────────────────────────────────────────────────────────────────────┘
 *   [spinner (hanya muncul saat memproses)]
 *   ❯ kotak input (border abu saat memproses, mencegah salah paham bisa submit paralel)
 *   Status bar: nama model · direktori kerja · petunjuk shortcut
 */
import React, { useState, useCallback, useRef } from 'react';
import { render, Box, Text, Static, useInput } from 'ink';
import Spinner from 'ink-spinner';
import { TOOL_DEFS, executeTool } from './tools.js';
import { buildSystem } from './prompt.js';

/** System prompt: perilaku akar + project context. Sumber tunggal di prompt.js,
 *  konsisten dengan repl.js. Di-enrich saat App dipanggil (cwd diteruskan). */
const SYSTEM_PROMPT = buildSystem(process.cwd());

/** Konsisten dengan MAX_TOOL_ROUNDS di repl.js: anti infinite loop + anti pembakaran biaya tak terkendali. */
const MAX_TOOL_ROUNDS = 25;

/**
 * Komponen root.
 *
 * Desain state:
 *   - messages array blok render (append-only), convo adalah array message API LLM
 *     (dipegang closure submit). Keduanya sengaja dipisah: blok render berisi
 *     informasi UI (penanda kind/error), message API harus ketat sesuai protokol.
 *   - busy + busyRef dua lapis pengaman: state menggerakkan UI, ref untuk
 *     pengecekan sinkron di callback async (setState itu async, hanya andalkan
 *     state akan terjadi race condition double-submit).
 */
export function App({ client, cwd, initialPrompt }) {
  const [messages, setMessages] = useState([]);   // daftar blok render
  const [busy, setBusy] = useState(false);        // sedang memproses? (kendalikan spinner & warna border input)
  const [input, setInput] = useState(initialPrompt ?? ''); // isi kotak input
  const busyRef = useRef(false);                  // mirror sinkron busy, untuk pengecekan di dalam submit

  /** Tambah satu blok render. Pakai setState fungsional agar push beruntun tidak kehilangan blok. */
  const push = useCallback((block) => setMessages((m) => [...m, block]), []);

  /**
   * Submit satu input user, jalankan agent loop lengkap.
   *
   * Perbedaan dengan repl.js: di TUI tidak ada terminal untuk konfirmasi y/N
   * (Ink monopoli stdin), jadi callback konfirmasi saat ini "catat + auto-allow".
   * Ini trade-off yang diketahui: di mode TUI perintah berisiko tidak akan
   * terinterupsi, ke depan bisa di-upgrade jadi dialog konfirmasi di dalam TUI.
   */
  const submit = useCallback(async () => {
    const text = input.trim();
    if (!text || busyRef.current) return;
    if (text === '/exit' || text === '/quit') process.exit(0);
    if (text === '/clear') { setMessages([]); setInput(''); return; }

    setInput('');
    setBusy(true); busyRef.current = true;
    push({ kind: 'user', text });

    // Array message API untuk percakapan ronde ini. Setiap submit mulai ulang
    // dari system prompt — artinya "setiap input adalah tugas independen,
    // tapi berbagi render riwayat yang sama".
    // TODO: ubah jadi convo lintas-turn yang dibagi, supaya benar-benar multi-turn.
    const convo = [{ role: 'system', content: SYSTEM_PROMPT }, { role: 'user', content: text }];

    // Callback konfirmasi risiko: strategi sementara mode TUI (lihat komentar fungsi).
    const confirm = async (q) => {
      push({ kind: 'tool', name: 'confirm', args: { command: q }, result: 'AUTO-APPROVED (TUI)' });
      return true;
    };

    try {
      for (let round = 0; round < MAX_TOOL_ROUNDS; round++) {
        const msg = await client.chat(convo, TOOL_DEFS);
        convo.push(msg);
        if (msg.content) push({ kind: 'assistant', text: msg.content });
        if (!msg.tool_calls?.length) break;

        for (const call of msg.tool_calls) {
          let args = {};
          // arguments berupa string JSON, sesekali model menghasilkan JSON tidak valid —
          // kalau gagal dianggap parameter kosong, biarkan lapisan tool mengembalikan
          // error yang terbaca, model bisa mencoba ulang sendiri.
          try { args = JSON.parse(call.function.arguments || '{}'); } catch {}
          let result, error = false;
          try {
            result = await executeTool(call.function.name, args, { cwd, confirm });
          } catch (err) {
            result = err.message; error = true;
          }
          push({ kind: 'tool', name: call.function.name, args, result, error });
          convo.push({ role: 'tool', tool_call_id: call.id, content: String(result).slice(0, 40_000) });
        }
      }
    } catch (err) {
      push({ kind: 'assistant', text: `error: ${err.message}` });
    }
    setBusy(false); busyRef.current = false;
  }, [input, cwd, push]);

  return (
    <Box flexDirection="column" height="100%">
      {/* Static: hanya merender item baru, tidak redraw seluruh riwayat setiap setState —
          ini optimasi performa kunci Ink untuk sesi panjang. */}
      <Static items={messages}>
        {(m, i) => m.kind === 'user'
          ? <UserBlock key={i} text={m.text} />
          : m.kind === 'assistant'
          ? <AssistantBlock key={i} text={m.text} />
          : <ToolBlock key={i} {...m} />}
      </Static>
      <Box marginTop={1} flexDirection="column">
        {busy && <Spinner label="thinking" />}
        <Box borderStyle="round" borderColor={busy ? 'gray' : 'cyan'} paddingX={1}>
          <Text color="cyan">❯ </Text>
          <TextInput value={input} onChange={setInput} onSubmit={submit} />
        </Box>
        <Text dimColor> {client.model} · {cwd} · /clear reset · /exit quit</Text>
      </Box>
    </Box>
  );
}

/** Blok input user: border rounded cyan, prefix ❯. */
function UserBlock({ text }) {
  return (
    <Box flexDirection="column" marginBottom={1}>
      <Box borderStyle="round" borderColor="cyan" paddingX={1}>
        <Text color="cyan">❯ {text}</Text>
      </Box>
    </Box>
  );
}

/** Blok balasan assistant: border rounded hijau. Tidak dirender kalau content kosong (turn tool-call murni). */
function AssistantBlock({ text }) {
  if (!text) return null;
  return (
    <Box flexDirection="column" marginBottom={1}>
      <Box borderStyle="round" borderColor="green" paddingX={1}>
        <Text>{text}</Text>
      </Box>
    </Box>
  );
}

/**
 * Blok tool call: baris tool kuning + kotak ringkasan hasil abu-abu.
 * error true → nama tool jadi merah dengan prefix ✗.
 * Hasil hanya ditampilkan 8 baris pertama — output panjang (file besar, log command)
 * tidak ada gunanya di TUI, konten lengkapnya sudah masuk konteks model.
 */
function ToolBlock({ name, args, result, error }) {
  const summary = name === 'run_bash' ? args.command
    : name === 'write_file' ? args.path
    : args.path ?? '';
  const label = error ? `✗ ${name}` : `⚙ ${name}`;
  const color = error ? 'red' : 'yellow';
  return (
    <Box flexDirection="column" marginBottom={1} paddingLeft={2}>
      <Text color={color}>{label} <Text dimColor>{summary}</Text></Text>
      {result != null && (
        <Box borderStyle="round" borderColor="gray" paddingX={1} marginTop={0}>
          <Text dimColor>{String(result).split('\n').slice(0, 8).join('\n')}</Text>
        </Box>
      )}
    </Box>
  );
}

/**
 * Kotak input controlled minimal, berbasis hook useInput milik ink.
 *
 * Alasan tidak pakai paket ink-text-input: manajemen kursor-nya kurang cocok
 * dengan border yang kita gambar sendiri, dan di sini hanya butuh tiga kemampuan
 * "input satu baris + enter submit + backspace hapus", menulis sendiri lebih terkontrol.
 *
 * Penanganan tombol:
 *   - Enter → onSubmit
 *   - Backspace/Delete → hapus karakter terakhir
 *   - Arrow/Tab/page up-down/Esc → abaikan (tidak berguna untuk input satu baris)
 *   - Ctrl+C → keluar proses (useInput butuh key.ctrl sebagai pembeda)
 *   - Karakter lain yang terlihat → append ke akhir input
 */
function TextInput({ value, onChange, onSubmit }) {
  useInput((data, key) => {
    if (key.return) { onSubmit(); return; }
    if (key.backspace || key.delete) { onChange(value.slice(0, -1)); return; }
    if (key.upArrow || key.downArrow || key.tab || key.pageUp || key.pageDown || key.escape) return;
    if (key.ctrl && data === 'c') { process.exit(0); }
    if (data) onChange(value + data);
  });
  return <Text>{value}</Text>;
}
