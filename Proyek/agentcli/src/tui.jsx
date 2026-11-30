/**
 * Kode sumber modul TUI (JSX).
 *
 * ⚠ File ini TIDAK langsung dieksekusi Node — Node native tidak mendukung JSX.
 * Rantai build: tui.jsx --esbuild--> tui.mjs --import--> src/main.js (mode TTY)
 * Setelah mengubah file ini, WAJIB jalankan `npm run build` untuk regenerate tui.mjs.
 *
 * Struktur antarmuka (gaya Gemini CLI / Antigravity):
 *   ┌ Header  : logo blok berwarna + nama/versi + provider/model + cwd       ┐
 *   │ Notice  : kotak tip border kiri kuning, esc untuk tutup                 │
 *   │ Static  : riwayat percakapan (append-only, ramah performa)              │
 *   │ Busy    : spinner saat model bekerja                                    │
 *   │ Dialog  : konfirmasi y/n (mode confirm)                                 │
 *   │ Input   : baris mode + kotak "> "                                       │
 *   │ Footer  : "? /help" kiri · "auto · model · temp" kanan                  │
 *   └─────────────────────────────────────────────────────────────────────────┘
 *
 * Mode persetujuan (shift+tab untuk berganti):
 *   - auto    : edit & perintah aman disetujui otomatis, perintah berisiko tetap
 *               muncul dialog konfirmasi
 *   - confirm : semua overwrite/edit/perintah berisiko memunculkan dialog y/n
 */
import React, { useState, useCallback, useRef, useEffect } from 'react';
import { render, Box, Text, Static, useInput } from 'ink';
import Spinner from 'ink-spinner';
import { readFileSync } from 'node:fs';
import { TOOL_DEFS, executeTool } from './tools.js';
import { buildSystem } from './prompt.js';
import { discoverSkills, loadSkill } from './skills.js';
import { fetchModels, switchModel } from './repl.js';
import {
  createSessionId,
  saveSession,
  listSessions,
  loadSession,
  formatSessions,
  messagesToBlocks,
} from './session.js';
import { UsageTracker, compactMessages, formatTokenCount } from './usage.js';
import { CheckpointStore, formatUndoResult } from './checkpoint.js';
import { McpManager } from './mcp.js';
import { formatSandboxStatus } from './sandbox.js';

/** Konsisten dengan MAX_TOOL_ROUNDS di repl.js: anti infinite loop + anti pembakaran biaya tak terkendali. */
const MAX_TOOL_ROUNDS = 25;

/** Versi dibaca sekali dari package.json (dipakai header). */
const VERSION = (() => {
  try {
    return JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8')).version;
  } catch {
    return 'dev';
  }
})();

/** Nama pendek model untuk status bar (buang prefix routing panjang). */
const shortModel = (m) => m.split('/').pop();

/** Host penyedia, untuk header (mis. router.fajriag.ai.id). */
function providerHost(url) {
  try { return new URL(url).host; } catch { return url; }
}

/**
 * Komponen root.
 *
 * Desain state:
 *   - messages array blok render (append-only), convo adalah array message API LLM
 *     (persist lintas-turn lewat convoRef)
 *   - busy + busyRef dua lapis pengaman: state menggerakkan UI, ref untuk
 *     pengecekan sinkron di callback async
 *   - mode + modeRef: mode persetujuan, ref agar closure submit selalu membaca nilai terkini
 *   - pending: dialog konfirmasi aktif { question, resolve } — submit menunggu
 *     promise-nya; useInput global menangkap y/n
 */
export function App({ client, cwd, initialPrompt, stream = true, resume = null, sandbox: initialSandbox = false }) {
  // Inisialisasi sesi sekali di render pertama (dukung --resume sebelum pesan pertama).
  const initRef = useRef(null);
  if (!initRef.current) {
    let sid = createSessionId();
    let convo = [{ role: 'system', content: buildSystem(cwd) }];
    let blocks = [];
    if (resume) {
      const ref = resume === true ? '1' : resume;
      const loaded = loadSession(ref);
      if (loaded) {
        sid = loaded.id;
        convo = Array.isArray(loaded.messages) ? [...loaded.messages] : [];
        if (convo[0]?.role !== 'system') convo.unshift({ role: 'system', content: buildSystem(cwd) });
        const turns = convo.filter((m) => m.role === 'user').length;
        blocks = [
          ...messagesToBlocks(convo),
          { kind: 'assistant', text: `sesi dimuat: ${sid} (${turns} turn)` },
        ];
      } else {
        blocks = [{ kind: 'assistant', text: `sesi "${ref}" tidak ditemukan — mulai sesi baru` }];
      }
    }
    initRef.current = { sid, convo, blocks };
  }

  const [messages, setMessages] = useState(initRef.current.blocks); // daftar blok render
  // Ink <Static> melacak indeks internal: ganti key saat reset/resume agar blok baru tetap ter-render.
  const [staticEpoch, setStaticEpoch] = useState(0);
  const [busy, setBusy] = useState(false);        // sedang memproses?
  const [input, setInput] = useState(initialPrompt ?? '');
  const [mode, setMode] = useState('auto');       // 'auto' | 'confirm'
  const [sandbox, setSandbox] = useState(Boolean(initialSandbox));
  const [pending, setPending] = useState(null);   // dialog konfirmasi aktif
  const [modelPicker, setModelPicker] = useState(null); // picker /model { models, filter, index }
  const [modelName, setModelName] = useState(client.model);
  const [usageTick, setUsageTick] = useState(0);  // picu re-render footer saat token bertambah
  const [notice, setNotice] = useState(true);     // notice box, esc untuk tutup
  // Teks yang sedang mengalir (streaming) dirender di area dinamis, bukan Static:
  // Static append-only dan tidak bisa di-update per token. Setelah ronde selesai,
  // teks dipindah ke Static sebagai blok permanen agar urutan tetap kronologis.
  const [live, setLive] = useState('');
  const liveRef = useRef('');
  const liveTimerRef = useRef(null);
  const busyRef = useRef(false);
  const modeRef = useRef('auto');
  const sandboxRef = useRef(Boolean(initialSandbox));
  const sessionIdRef = useRef(initRef.current.sid);
  const usageRef = useRef(new UsageTracker());
  const checkpointsRef = useRef(null);
  if (!checkpointsRef.current) checkpointsRef.current = new CheckpointStore(initRef.current.sid);
  const mcpRef = useRef(null);
  const mcpReadyRef = useRef(null);
  // Percakapan lintas-turn: persist sepanjang sesi (multi-turn seperti REPL).
  const convoRef = useRef(initRef.current.convo);

  useEffect(() => {
    const mgr = new McpManager(cwd);
    mcpRef.current = mgr;
    mcpReadyRef.current = mgr.reload().catch(() => {});
    return () => { mgr.closeAll(); };
  }, [cwd]);

  const onUsage = useCallback((u) => {
    usageRef.current.record(u, client.model);
    setUsageTick((t) => t + 1);
  }, [client]);

  /**
   * Throttle render streaming (~60ms). Satu setState per token membuat Ink
   * me-render puluhan kali per detik — boros dan bikin layar berkedip.
   */
  const scheduleLive = useCallback(() => {
    if (liveTimerRef.current) return;
    liveTimerRef.current = setTimeout(() => {
      liveTimerRef.current = null;
      setLive(liveRef.current);
    }, 60);
  }, []);

  /** Kosongkan buffer streaming + batalkan flush tertunda (dipanggil tiap akhir ronde). */
  const resetLive = useCallback(() => {
    liveRef.current = '';
    if (liveTimerRef.current) {
      clearTimeout(liveTimerRef.current);
      liveTimerRef.current = null;
    }
    setLive('');
  }, []);

  // Bersihkan timer saat komponen unmount (proses keluar di tengah streaming).
  useEffect(() => () => clearTimeout(liveTimerRef.current), []);

  const cycleMode = useCallback(() => {
    setMode((m) => {
      const next = m === 'auto' ? 'confirm' : 'auto';
      modeRef.current = next;
      return next;
    });
  }, []);

  /** Tambah satu blok render. Pakai setState fungsional agar push beruntun tidak kehilangan blok. */
  const push = useCallback((block) => setMessages((m) => [...m, block]), []);

  /**
   * Submit satu input user, jalankan agent loop lengkap.
   *
   * Konfirmasi di dalam TUI: callback confirm menampilkan dialog y/n di dalam
   * layar (Ink memonopoli stdin, tidak bisa rl.question seperti REPL).
   * Mode auto → setujui otomatis; mode confirm → user menjawab.
   */
  const submit = useCallback(async (override) => {
    const text = String(override ?? input).trim();
    if (!text || busyRef.current) return;
    if (text === '/exit' || text === '/quit') {
      mcpRef.current?.closeAll();
      process.exit(0);
    }
    if (text === '/help') {
      push({
        kind: 'assistant',
        text: [
          '/help            bantuan ini',
          '/model [f|id]    daftar/pilih/ganti model',
          '/skills [nama]   daftar skill / tampilkan isi',
          '/mcp [reload]    status server MCP & daftar tool',
          '/sandbox [on|off] status/toggle sandbox run_bash',
          '/sessions        daftar sesi tersimpan',
          '/resume [no|id]  lanjutkan sesi sebelumnya',
          '/checkpoints     daftar checkpoint file',
          '/undo [no]       kembalikan file & giliran terakhir',
          '/stats (/cost)   statistik token & estimasi biaya',
          '/compact [fokus] padatkan riwayat percakapan lama',
          '/clear           reset riwayat percakapan',
          '/exit            keluar',
          'shift+tab        ganti mode auto/confirm',
          'esc              tutup notice',
        ].join('\n'),
      });
      setInput('');
      return;
    }
    if (text === '/model' || text.startsWith('/model ')) {
      const arg = text.slice('/model'.length).trim();
      setInput('');
      setBusy(true); busyRef.current = true;
      let models = [];
      let fetchErr = null;
      try {
        models = await fetchModels(client, arg || undefined);
      } catch (err) {
        fetchErr = err;
      } finally {
        setBusy(false); busyRef.current = false;
      }

      // Argumen cocok persis dengan ID, atau provider tidak mendukung /models tapi user memberi ID manual.
      if (arg && (models.includes(arg) || !models.length)) {
        switchModel(client, arg);
        setModelName(arg);
        push({ kind: 'assistant', text: `model diganti → ${arg}` });
        return;
      }
      if (fetchErr) {
        push({
          kind: 'assistant',
          text: `${fetchErr.message}\nmodel aktif: ${client.model}\nketik manual: /model <model-id>`,
        });
        return;
      }
      if (!models.length) {
        push({ kind: 'assistant', text: 'tidak ada model yang cocok' });
        return;
      }
      setModelPicker({ models, filter: '', index: 0 });
      return;
    }
    if (text === '/skills' || text.startsWith('/skills ')) {
      // Sama seperti REPL: daftar dulu, isi penuh hanya saat /skills <nama>.
      // Model memuat skill lewat tool `skill`, bukan lewat perintah ini.
      const arg = text.slice('/skills'.length).trim();
      const skills = discoverSkills(cwd);
      if (!arg) {
        push({
          kind: 'assistant',
          text: skills.length
            ? skills.map((s) => `${s.name} — ${s.description}\n  ${s.source}`).join('\n\n')
            : 'belum ada skill — buat skills/<nama>/SKILL.md atau ~/.config/agentcli/skills/<nama>/SKILL.md',
        });
      } else {
        const body = loadSkill(cwd, arg);
        push({
          kind: 'assistant',
          text: body
            ? body.trim()
            : `skill "${arg}" tidak ditemukan (tersedia: ${skills.map((s) => s.name).join(', ') || 'tidak ada'})`,
        });
      }
      setInput('');
      return;
    }
    if (text === '/mcp' || text.startsWith('/mcp ')) {
      const arg = text.slice('/mcp'.length).trim();
      setInput('');
      setBusy(true); busyRef.current = true;
      try {
        await mcpReadyRef.current;
        if (arg === 'reload') await mcpRef.current?.reload();
        push({ kind: 'assistant', text: mcpRef.current?.formatStatus() ?? 'MCP belum siap' });
      } finally {
        setBusy(false); busyRef.current = false;
      }
      return;
    }
    if (text === '/sandbox' || text.startsWith('/sandbox ')) {
      const arg = text.slice('/sandbox'.length).trim().toLowerCase();
      let next = sandboxRef.current;
      if (arg === 'on' || arg === '1' || arg === 'true') next = true;
      else if (arg === 'off' || arg === '0' || arg === 'false') next = false;
      sandboxRef.current = next;
      setSandbox(next);
      push({ kind: 'assistant', text: formatSandboxStatus(next) });
      setInput('');
      return;
    }
    if (text === '/sessions') {
      push({ kind: 'assistant', text: formatSessions(listSessions()) });
      setInput('');
      return;
    }
    if (text === '/resume' || text.startsWith('/resume ')) {
      const arg = text.slice('/resume'.length).trim();
      if (!arg) {
        const sessions = listSessions();
        const body = formatSessions(sessions);
        push({
          kind: 'assistant',
          text: sessions.length ? `${body}\n\nlanjutkan: /resume <nomor|id>` : body,
        });
        setInput('');
        return;
      }
      const loaded = loadSession(arg);
      if (!loaded) {
        push({ kind: 'assistant', text: `sesi "${arg}" tidak ditemukan` });
        setInput('');
        return;
      }
      const restored = Array.isArray(loaded.messages) ? [...loaded.messages] : [];
      if (restored[0]?.role !== 'system') restored.unshift({ role: 'system', content: buildSystem(cwd) });
      convoRef.current = restored;
      sessionIdRef.current = loaded.id;
      checkpointsRef.current.reset(loaded.id);
      const turns = restored.filter((m) => m.role === 'user').length;
      setMessages([
        ...messagesToBlocks(restored),
        { kind: 'assistant', text: `sesi dimuat: ${loaded.id} (${turns} turn)` },
      ]);
      setStaticEpoch((e) => e + 1);
      setInput('');
      return;
    }
    if (text === '/checkpoints') {
      push({ kind: 'assistant', text: checkpointsRef.current.formatList(cwd) });
      setInput('');
      return;
    }
    if (text === '/undo' || text.startsWith('/undo ')) {
      const ref = text.slice('/undo'.length).trim() || null;
      const res = checkpointsRef.current.undo(ref, convoRef.current);
      if (!res.ok) {
        push({ kind: 'assistant', text: res.reason });
      } else {
        setMessages([
          ...messagesToBlocks(convoRef.current),
          { kind: 'assistant', text: formatUndoResult(res, cwd) },
        ]);
        setStaticEpoch((e) => e + 1);
        setUsageTick((t) => t + 1);
        if (convoRef.current.some((m) => m.role === 'user')) {
          try { saveSession({ id: sessionIdRef.current, cwd, model: client.model, messages: convoRef.current }); } catch { /* non-fatal */ }
        }
      }
      setInput('');
      return;
    }
    if (text === '/stats' || text === '/cost') {
      push({ kind: 'assistant', text: usageRef.current.formatSummary(convoRef.current, client.model) });
      setInput('');
      return;
    }
    if (text === '/compact' || text.startsWith('/compact ')) {
      const instruction = text.slice('/compact'.length).trim();
      setInput('');
      setBusy(true); busyRef.current = true;
      try {
        const res = await compactMessages(client, convoRef.current, { instruction, onUsage });
        if (!res.compacted) {
          push({ kind: 'assistant', text: res.reason });
        } else {
          const info =
            `konteks dipadatkan: ${res.beforeCount} → ${res.afterCount} pesan ` +
            `(~${formatTokenCount(res.beforeTokens)} → ~${formatTokenCount(res.afterTokens)} tok)`;
          setMessages([
            ...messagesToBlocks(convoRef.current),
            { kind: 'assistant', text: info },
          ]);
          setStaticEpoch((e) => e + 1);
          setUsageTick((t) => t + 1);
          try { saveSession({ id: sessionIdRef.current, cwd, model: client.model, messages: convoRef.current }); } catch { /* non-fatal */ }
        }
      } catch (err) {
        push({ kind: 'assistant', text: `gagal memadatkan: ${err.message}` });
      } finally {
        setBusy(false); busyRef.current = false;
      }
      return;
    }
    if (text === '/clear') {
      setMessages([]);
      setStaticEpoch((e) => e + 1);
      // Rebuild + ID sesi baru: sesi sebelumnya tetap aman di disk.
      convoRef.current = [{ role: 'system', content: buildSystem(cwd) }];
      sessionIdRef.current = createSessionId();
      checkpointsRef.current.reset(sessionIdRef.current);
      usageRef.current.reset();
      setUsageTick((t) => t + 1);
      setInput('');
      return;
    }

    setInput('');
    setBusy(true); busyRef.current = true;
    push({ kind: 'user', text });

    const convo = convoRef.current;
    checkpointsRef.current.beginTurn(text, convo.length);
    convo.push({ role: 'user', content: text });

    // Dialog konfirmasi: promise yang di-resolve oleh useInput y/n di App.
    const confirm = (q) => {
      if (modeRef.current === 'auto') {
        push({ kind: 'tool', name: 'confirm', args: { command: q }, result: 'AUTO-APPROVED (auto mode)' });
        return Promise.resolve(true);
      }
      return new Promise((resolve) => setPending({ question: q, resolve }));
    };

    try {
      await mcpReadyRef.current;
      const mcp = mcpRef.current;
      const tools = [...TOOL_DEFS, ...(mcp?.toolDefs() ?? [])];
      for (let round = 0; round < MAX_TOOL_ROUNDS; round++) {
        resetLive();
        // stream=false → perilaku lama (tunggu jawaban penuh). Dipakai untuk
        // provider yang belum mendukung SSE (flag --no-stream).
        const onDelta = stream
          ? (t) => { liveRef.current += t; scheduleLive(); }
          : undefined;
        const msg = await client.chat(convo, tools, { onDelta, onUsage });
        convo.push(msg);
        // Finalisasi SEBELUM tool berikutnya dieksekusi: pindahkan teks streaming
        // ke Static dulu, supaya blok tool tampil di bawahnya (urutan kronologis).
        const streamedText = liveRef.current;
        resetLive();
        if (msg.content) push({ kind: 'assistant', text: msg.content });
        else if (streamedText) push({ kind: 'assistant', text: streamedText });
        if (!msg.tool_calls?.length) break;

        for (const call of msg.tool_calls) {
          let args = {};
          // arguments berupa string JSON; JSON rusak dianggap parameter kosong,
          // lapisan tool mengembalikan error yang terbaca, model bisa mencoba ulang.
          try { args = JSON.parse(call.function.arguments || '{}'); } catch {}
          let result, error = false;
          try {
            result = await executeTool(call.function.name, args, {
              cwd,
              confirm,
              onBeforeWrite: (p) => checkpointsRef.current.captureFile(p),
              mcp,
              sandbox: sandboxRef.current,
            });
          } catch (err) {
            result = err.message; error = true;
          }
          push({ kind: 'tool', name: call.function.name, args, result, error });
          convo.push({ role: 'tool', tool_call_id: call.id, content: String(result).slice(0, 40_000) });
        }
      }
      // Auto-save tiap selesai giliran supaya bisa di-`/resume`.
      if (convo.some((m) => m.role === 'user')) {
        try { saveSession({ id: sessionIdRef.current, cwd, model: client.model, messages: convo }); } catch { /* non-fatal */ }
      }
    } catch (err) {
      // Jaga protokol: buang seluruh turn yang menggantung (user + assistant
      // tool_calls parsial + tool result yang belum lengkap). Kalau hanya user
      // yang di-pop, assistant dengan tool_calls tanpa semua hasil tool akan
      // ditolak provider pada request berikutnya.
      while (convo.length && convo.at(-1).role !== 'user') convo.pop();
      if (convo.at(-1)?.role === 'user') convo.pop();
      resetLive(); // buang teks parsial: blok error di bawah menggantikannya
      push({ kind: 'assistant', text: `error: ${err.message}` });
    } finally {
      checkpointsRef.current.commitTurn();
    }
    setBusy(false); busyRef.current = false;
  }, [input, cwd, push, stream, scheduleLive, resetLive, onUsage, client]);

  // Handler global: y/n saat dialog konfirmasi aktif.
  useInput((chars, key) => {
    if (!pending) return;
    if (/^y$/i.test(chars) || key.return) { pending.resolve(true); setPending(null); }
    else if (/^n$/i.test(chars) || key.escape) { pending.resolve(false); setPending(null); }
  }, { isActive: !!pending });

  // Handler global: navigasi & filter saat picker /model aktif.
  useInput((chars, key) => {
    if (!modelPicker) return;
    const filtered = modelPicker.filter
      ? modelPicker.models.filter((m) => m.toLowerCase().includes(modelPicker.filter.toLowerCase()))
      : modelPicker.models;
    const idx = Math.min(modelPicker.index, Math.max(0, filtered.length - 1));

    const commitPick = (rawFilter) => {
      const f = rawFilter.trim();
      const list = f
        ? modelPicker.models.filter((m) => m.toLowerCase().includes(f.toLowerCase()))
        : modelPicker.models;
      let chosen = list[Math.min(modelPicker.index, Math.max(0, list.length - 1))];
      if (!chosen && f) {
        const byNum = Number.parseInt(f, 10);
        if (Number.isInteger(byNum) && String(byNum) === f && byNum >= 1 && byNum <= modelPicker.models.length) {
          chosen = modelPicker.models[byNum - 1];
        } else {
          chosen = f; // ID literal
        }
      }
      setModelPicker(null);
      if (chosen) {
        switchModel(client, chosen);
        setModelName(chosen);
        push({ kind: 'assistant', text: `model diganti → ${chosen}` });
      }
    };

    if (key.escape) {
      setModelPicker(null);
      push({ kind: 'assistant', text: 'pemilihan model dibatalkan' });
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

  // Esc menutup notice box (hanya saat tidak ada dialog/picker aktif).
  useInput((chars, key) => {
    if (key.escape) setNotice(false);
  }, { isActive: notice && !pending && !modelPicker });

  return (
    <Box flexDirection="column" height="100%">
      {/* Header ikut riwayat (Static pertama), jadi tidak memakan layar selamanya. */}
      <Static key={staticEpoch} items={[{ kind: 'header' }, ...messages]}>
        {(m, i) => m.kind === 'header'
          ? <Header key={i} client={client} cwd={cwd} />
          : m.kind === 'user'
          ? <UserBlock key={i} text={m.text} />
          : m.kind === 'assistant'
          ? <AssistantBlock key={i} text={m.text} />
          : <ToolBlock key={i} {...m} />}
      </Static>

      <Box flexDirection="column">
        {notice && <Notice onClose={() => setNotice(false)} />}
        {/* Ada teks streaming → tampilkan teksnya; spinner hanya saat menunggu
            token pertama atau saat tool sedang dieksekusi. */}
        {busy && (live ? <StreamingBlock text={live} /> : <Spinner label="thinking" />)}
        {pending && <ConfirmDialog question={pending.question} />}
        {modelPicker && <ModelPicker picker={modelPicker} activeModel={modelName} />}

        <Box marginTop={1} flexDirection="column">
          <Text dimColor>
            {mode === 'auto'
              ? 'auto mode: edits & safe commands auto-approved (shift+tab to cycle)'
              : 'confirm mode: ask before edits & risky commands (shift+tab to cycle)'}
          </Text>
          <Box borderStyle="round" borderColor={busy ? 'gray' : 'cyan'} paddingX={1}>
            <Text color="cyan">&gt; </Text>
            {input ? <Text>{input}</Text> : <Text dimColor>{pending || modelPicker ? 'pilih di dialog atas…' : 'Type a message…'}</Text>}
            <Text inverse> </Text>
            {/* useInput tidak merender apa pun; harus dipasang di dalam tree
                supaya Ink mengaitkan stdin ke handler-nya. */}
            <TextInput
              value={input}
              onChange={setInput}
              onSubmit={submit}
              onCycleMode={cycleMode}
              disabled={!!pending || !!modelPicker}
            />
          </Box>
          <Box justifyContent="space-between">
            <Text dimColor>? /help untuk shortcut</Text>
            <Text dimColor>
              <Text color={mode === 'auto' ? 'green' : 'yellow'}>{mode}</Text>
              {sandbox ? <Text color="cyan">{' · sandbox'}</Text> : null}
              {' · '}{shortModel(modelName)}{' · '}{usageRef.current.formatFooter(convoRef.current)}
              {usageTick < 0 ? '' : ''}
            </Text>
          </Box>
        </Box>
      </Box>
    </Box>
  );
}

/** Logo blok berwarna + identitas agent (gaya Antigravity/Gemini CLI). */
function Header({ client, cwd }) {
  return (
    <Box marginBottom={1}>
      <Box flexDirection="column">
        <Text color="#61afef">  ██████  </Text>
        <Text color="#c678dd"> ██    ██ </Text>
        <Text color="#98c379"> ████████ </Text>
        <Text color="#e5c07b"> ██    ██ </Text>
        <Text color="#56b6c2"> ██    ██ </Text>
      </Box>
      <Box flexDirection="column" marginLeft={2}>
        <Text bold color="white">agentcli <Text dimColor>v{VERSION}</Text></Text>
        <Text dimColor>{providerHost(client.baseURL)} · {shortModel(client.model)}</Text>
        <Text dimColor>{cwd}</Text>
      </Box>
    </Box>
  );
}

/** Notice box: border kiri kuning, esc untuk tutup. */
function Notice({ onClose }) {
  return (
    <Box borderStyle="single" borderTop={false} borderBottom={false} borderRight={false}
         borderColor="yellow" paddingLeft={1} flexDirection="column" marginBottom={1}>
      <Text bold>Tips</Text>
      <Text dimColor>/help daftar perintah · /model ganti model · /skills skill · /resume lanjut sesi · /clear reset</Text>
      <Text dimColor>esc to dismiss</Text>
    </Box>
  );
}

/** Dialog konfirmasi y/n (mode confirm) — dirender di atas baris input. */
function ConfirmDialog({ question }) {
  return (
    <Box borderStyle="round" borderColor="yellow" paddingX={1} flexDirection="column" marginBottom={1}>
      <Text>{question}</Text>
      <Text color="yellow">y = lanjutkan · n / esc = batalkan</Text>
    </Box>
  );
}

/** Picker interaktif /model: navigasi ↑/↓, filter live, enter pilih, esc batal. */
function ModelPicker({ picker, activeModel }) {
  const MAX_VISIBLE = 10;
  const filtered = picker.filter
    ? picker.models.filter((m) => m.toLowerCase().includes(picker.filter.toLowerCase()))
    : picker.models;
  const idx = Math.min(picker.index, Math.max(0, filtered.length - 1));
  const start = Math.max(0, Math.min(idx - Math.floor(MAX_VISIBLE / 2), filtered.length - MAX_VISIBLE));
  const visible = filtered.slice(start, start + MAX_VISIBLE);

  return (
    <Box borderStyle="round" borderColor="cyan" paddingX={1} flexDirection="column" marginBottom={1}>
      <Text bold color="cyan">Pilih model <Text dimColor>(aktif: {shortModel(activeModel)})</Text></Text>
      <Text dimColor>filter: {picker.filter || '(ketik untuk menyaring atau nomor)'}</Text>
      {visible.length ? visible.map((m, i) => {
        const realIdx = start + i;
        const selected = realIdx === idx;
        return (
          <Text key={m} color={selected ? 'cyan' : undefined} bold={selected}>
            {selected ? '▸ ' : '  '}{String(realIdx + 1).padStart(2)}. {m}{m === activeModel ? ' *' : ''}
          </Text>
        );
      }) : (
        <Text dimColor>  (tidak ada yang cocok — enter pakai "{picker.filter}" sebagai ID literal)</Text>
      )}
      <Text dimColor>↑/↓ geser · enter pilih · esc batal ({filtered.length} model)</Text>
    </Box>
  );
}

/** Blok input user: border rounded cyan, prefix >. */
function UserBlock({ text }) {
  return (
    <Box flexDirection="column" marginBottom={1}>
      <Box borderStyle="round" borderColor="cyan" paddingX={1}>
        <Text color="cyan">&gt; {text}</Text>
      </Box>
    </Box>
  );
}

/** Blok balasan assistant: border rounded hijau. Tidak dirender kalau kosong. */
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

/** Blok balasan yang sedang streaming: border hijau + kursor statis. */
function StreamingBlock({ text }) {
  return (
    <Box flexDirection="column" marginBottom={1}>
      <Box borderStyle="round" borderColor="green" paddingX={1}>
        <Text>{text}<Text color="cyan">▋</Text></Text>
      </Box>
    </Box>
  );
}

/**
 * Blok tool call: baris tool kuning + kotak ringkasan hasil abu-abu.
 * error true → nama tool jadi merah dengan prefix ✗.
 * Hasil hanya 8 baris pertama — konten lengkapnya sudah masuk konteks model.
 */
function ToolBlock({ name, args, result, error }) {
  const summary = name === 'run_bash' ? args.command
    : name === 'write_file' || name === 'edit_file' ? args.path
    : name === 'skill' ? args.name
    : name === 'web_fetch' ? args.url
    : name === 'web_search' ? args.query
    : args.path ?? args.pattern ?? '';
  const label = error ? `✗ ${name}` : `⚙ ${name}`;
  const color = error ? 'red' : 'yellow';
  return (
    <Box flexDirection="column" marginBottom={1} paddingLeft={2}>
      <Text color={color}>{label} <Text dimColor>{summary}</Text></Text>
      {result != null && (
        <Box borderStyle="round" borderColor="gray" paddingX={1}>
          <Text dimColor>{String(result).split('\n').slice(0, 8).join('\n')}</Text>
        </Box>
      )}
    </Box>
  );
}

/**
 * Input satu baris berbasis useInput.
 * Tombol:
 *   - Enter → submit, Backspace → hapus, shift+tab → ganti mode
 *   - Ctrl+C → keluar; arrow/tab/page → diabaikan (input satu baris)
 *   - Saat dialog konfirmasi aktif, input dinonaktifkan (isActive=false)
 */
function TextInput({ value, onChange, onSubmit, onCycleMode, disabled }) {
  useInput((data, key) => {
    if (key.ctrl && data === 'c') { process.exit(0); }
    if (key.tab) { onCycleMode(); return; } // shift+tab terlaporkan sebagai tab+shift di sebagian terminal
    if (key.return) { onSubmit(value); return; } // kirim teks eksplisit: state input belum tentu ter-flush
    if (key.backspace || key.delete) { onChange(value.slice(0, -1)); return; }
    if (key.upArrow || key.downArrow || key.pageUp || key.pageDown || key.escape) return;
    if (!data) return;
    // Satu event bisa berisi banyak karakter (paste, atau pty yang mengirim
    // "teks\r" sekaligus). Enter di dalam chunk tetap harus submit, bukan
    // ikut menjadi isi input.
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
