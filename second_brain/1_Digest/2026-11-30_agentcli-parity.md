# Digest — 2026-11-30 (sesi 5)

## Ses: Menuntaskan seluruh gap lanjutan `agentcli`

Seluruh 4 kelompok gap lanjutan dari `2026-11-30_agentcli-skills.md` (termasuk refactor `config.js`/`session.js`/`skills.js` yang sebelumnya berhenti di tengah jalan) diselesaikan dalam 7 vertical slice, zero dependency eksternal tambahan, teruji penuh, dan ter-commit atomik.

### Slice 1 — Config terpadu & Persistensi sesi (`de3aba2`)
- `src/config.js`: akar konfigurasi tunggal `~/.config/agentcli` dengan override `AGENTCLI_HOME`.
- `src/skills.js`: perbaikan import `configDir()` yang sebelumnya masih memanggil `os.homedir()`.
- `src/session.js`: simpan/daftar/muat/prune sesi JSON (maks 50 sesi), validasi ID anti path-traversal, preview pesan pertama, dan `messagesToBlocks()` untuk memulihkan tampilan TUI.
- REPL & TUI: auto-save tiap selesai turn, `/sessions`, `/resume [no|id]`, `/clear` membuka sesi baru (tidak menimpa sesi lama); key epoch `<Static>` TUI agar blok baru tetap ter-render setelah reset/resume.
- CLI (`src/main.js`, `bin/agentcli-tui.js`): flag `--resume [id]` / `-r [id]`.

### Slice 2 — Picker & filter interaktif `/model` di TUI (`7b437a7`)
- `src/tui.jsx`: `/model [filter]` memanggil `fetchModels()` lalu membuka overlay `ModelPicker` (navigasi `↑`/`↓`, filter live, pilih nomor, ID literal, `esc` batal).
- Exact match dan fallback saat provider tanpa `/models` tetap mengganti ID langsung; footer TUI reaktif terhadap perubahan model.

### Slice 3 — Statistik token/biaya & `/compact` (`9e2a11a`)
- `src/usage.js`: `UsageTracker` (angka resmi API + fallback estimasi ~4 char/token bila provider tak mengirim `usage`), tabel tarif model umum (model kustom tampil "tidak diketahui"), dan `compactMessages()` yang memadatkan giliran lama lewat LLM sambil menjaga system prompt + 2 giliran terakhir (dan pasangan `tool_calls`/`tool`) utuh.
- `src/llm.js`: ekstraksi `usage` pada jalur non-stream dan SSE.
- REPL & TUI: `/stats` (`/cost`), `/compact [fokus]`, serta ringkasan token/biaya di footer TUI.
- **Bugfix REPL**: ganti `rl.question + race close` ke async iterator `rl[Symbol.asyncIterator]()` supaya input multi-baris via pipe tetap ter-drain utuh meski EOF tiba saat request async berjalan.

### Slice 4 — Checkpointing file otomatis & `/undo` (`1aae980`)
- `src/checkpoint.js`: snapshot isi asli file sekali per turn sebelum `write_file`/`edit_file` menulis ke disk; disimpan di `~/.config/agentcli/checkpoints/<sessionId>.json` agar bertahan saat `/resume`.
- REPL & TUI: `/checkpoints` dan `/undo [no]` (memulihkan file lama, menghapus file yang baru dibuat, mendukung cascade multi-turn, sekaligus memundurkan percakapan).

### Slice 5 — Tool web (`web_fetch`, `web_search`) (`f9f11c5`)
- `src/web.js`: zero-dependency berbasis `fetch` bawaan Node.
  - `web_fetch`: konversi HTML→teks polos, decode entitas HTML, batas 20k karakter, tolak konten biner.
  - `web_search`: DuckDuckGo HTML lite (dengan unwrap `uddg`) atau endpoint JSON kustom via `AGENTCLI_SEARCH_URL`.
  - Proteksi SSRF: menolak protokol non-http(s) serta host loopback/privat/link-local termasuk di setiap hop redirect.
- `src/tools.js`: tool bawaan kini berjumlah 10.

### Slice 6 — Klien MCP stdio JSON-RPC 2.0 (`803a362`)
- `src/mcp.js`: baca `~/.config/agentcli/mcp.json` dan `<cwd>/.agentcli/mcp.json` (proyek menimpa global), spawn server stdio, handshake `initialize` + `notifications/initialized` + `tools/list`, dispatch `tools/call` dengan nama `mcp__<server>__<tool>`, isolasi kegagalan per server, dan cleanup child process saat keluar.
- REPL, headless, & TUI: tool MCP otomatis ikut dikirim ke model; perintah `/mcp` dan `/mcp reload`.

### Slice 7 — Sandbox `run_bash` (`c4850d8`)
- `src/sandbox.js`: sanitasi env rahasia (`*_API_KEY`, `*_SECRET`, `*_TOKEN`, `AWS_*`, dll.), guard kebijakan lintas OS (blokir `sudo` & akses `~/.ssh`, `~/.aws`, `~/.gnupg`, `/etc/shadow`), serta isolasi tulis OS-level (macOS `sandbox-exec` Seatbelt, Linux `bwrap`, fallback `policy-only`).
- `src/tools.js`: perluasan pola `RISKY` (`git reset --hard`, `git clean -f`, `sudo`).
- CLI & interaktif: flag `--sandbox` / `AGENTCLI_SANDBOX=1`, perintah `/sandbox [on|off]`, dan badge `sandbox` di footer TUI.

### Verifikasi akhir
Seluruh suite lulus setelah build final `src/tui.mjs`:
- `Tester/test_agentcli_session.mjs` — PASS
- `Tester/test_agentcli_tui_model.mjs` — PASS
- `Tester/test_agentcli_usage_compact.mjs` — PASS
- `Tester/test_agentcli_checkpoint.mjs` — PASS
- `Tester/test_agentcli_web.mjs` — PASS
- `Tester/test_agentcli_mcp.mjs` — PASS
- `Tester/test_agentcli_sandbox.mjs` — PASS (`backend=macos-seatbelt`)
- `Tester/test_tui_render.mjs` via `script` PTY nyata — PASS
