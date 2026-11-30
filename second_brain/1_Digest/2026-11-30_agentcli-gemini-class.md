# Digest — 2026-11-30 (sesi 3)

## Ses: Upgrade agentcli ke kelas Gemini CLI
Target dari user: "smpurnakan, mau sekelas gemini cli". Dikerjakan per-slice, tiap slice teruji & ter-commit.

### Slice 1 — Streaming SSE (`llm.js`, `repl.js`, `main.js`)
- `LLMClient.chat()` kini dua mode: non-streaming (lama) & streaming SSE via `opts.onDelta`.
- Delta `content` diteruskan live; delta `tool_calls` diakumulasi per index (name/arguments datang terpotong antar chunk).
- REPL & headless mencetak token live; flag `--no-stream` untuk provider tanpa dukungan SSE.
- Verifikasi: 12 delta tercatat menyebar 3.4s→4.8s (bukan sekali jalan); tool-calling tetap benar di jalur stream.

### Slice 2 — Tool baru (`tools.js`)
- `edit_file`: replace exact substring, error terpandu untuk not-found & multi-occurrence, opsi `replace_all`.
- `glob`: matcher zero-dep (`**`, `*`, `?`), walker skip `node_modules`/`.git`/dotdir, cap 200 hasil.
- `grep`: regex JS per baris, filter glob `include`, cap 200 baris.
- Total tool kini 7: read_file, write_file, edit_file, list_dir, glob, grep, run_bash.

### Slice 3 — Project context + perintah REPL (`prompt.js`)
- Modul `src/prompt.js`: sumber tunggal system prompt untuk REPL/headless/TUI.
- `buildSystem(cwd)` memuat `AGENTS.md`/`CLAUDE.md`/`GEMINI.md` pertama yang ditemukan (cap 12KB) — padanan `GEMINI.md`.
- Bug ditemukan & diperbaiki: `/clear` dan `/exit` dijanjikan banner tapi **tidak pernah di-handle** (malah dikirim ke model). Kini ditangani; `/clear` rebuild system prompt; `/exit` keluar bersih tanpa warning top-level await.
- TUI di-rebuild (`npm run build`) dan ikut memakai prompt bersama (salinan lamanya sempat terpotong).

### Slice 4 — Konfirmasi & diff preview (`tools.js`)
- **Bug keamanan serius ditemukan**: `executeTool` sinkron padahal `confirm()` mengembalikan Promise → `!confirm(...)` selalu false → **semua gate konfirmasi tembus tanpa pernah bertanya**.
- Fix: `executeTool` kini `async`, semua gate di-`await`. Pemanggil (REPL, headless, TUI) di-`await`-kan.
- Preview diff LCS-based (cap 40 baris) ditampilkan di prompt konfirmasi untuk `write_file` (overwrite) dan `edit_file` — ala Gemini CLI.
- `write_file` konten identik → skip tanpa tanya ("unchanged").
- Implikasi: headless tanpa `--yes` kini benar-benar skip operasi overwrite/edit/risky (sebelumnya tembus karena bug).

### Verifikasi akhir
- Unit: 4 skenario `edit_file`, 6 skenario gate konfirmasi (NO/YES/identical), diff `a,b,c → a,B,c` = `- b / + B`.
- E2E: agent memakai `glob → read_file → edit_file → read_file` untuk mengedit file di `/tmp/agentcli_e2e` — konten final benar.

### Gap tersisa menuju paritas penuh Gemini CLI (kandidat sesi berikut)
- Streaming di TUI (kini masih non-streaming; Static Ink append-only perlu blok yang bisa di-update).
- Persistensi sesi (/resume), riwayat lintas-turn di TUI (TODO lama di tui.jsx).
- Tool web (`web_fetch`/`web_search`), checkpointing, sandboxing, MCP.
- `/model` di TUI; multi-file refactor tetap andal di model kecil.

### Komit
`e834e98` bootstrap → `f9e23f8` streaming → `8809823` tools baru → `5df19d1` prompt/context/commands → `3702ae3` security gate + diff.
