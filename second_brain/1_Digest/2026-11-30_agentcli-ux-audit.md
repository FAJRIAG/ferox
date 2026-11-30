# Digest — 2026-11-30 (sesi 7)

## Ses: Visibilitas proses live, perbaikan quit, audit 12 bug, & rencana migrasi Rust

### 1. Visibilitas proses agent live (`a3e2b0b`)
- Fix bug `<Spinner label="thinking" />`: `ink-spinner` mengabaikan prop `label` sehingga sebelumnya hanya tampil 1 titik tanpa teks.
- `openai-client.js`: teruskan `delta.reasoning_content` / `delta.reasoning` dan progres streaming `delta.tool_calls`.
- `os-sandbox.js`: tambah `execDirectAsync` & `execSandboxedAsync` berbasis `spawn` agar `run_bash` non-blocking dan stdout/stderr mengalir live.
- TUI: tambah `ActivityPanel` (spinner + fase aktif + nomor ronde + timer berjalan + pratinjau live reasoning + live stdout `run_bash`) dan durasi pada setiap `ToolBlock`.
- REPL & Headless: tampilkan ronde, reasoning live, persiapan tool, live stdout `run_bash`, dan durasi selesai.
- Test: `Tester/test_agentcli_progress.mjs`.

### 2. Perbaikan mekanisme keluar (`501e127`)
- `entry.js` & `tui-entry.js`: perbaiki `await waitUntilExit` → `await waitUntilExit()` + `process.exit(0)`.
- `App.jsx`: pakai `useApp().exit()` agar kursor & raw mode terminal pulih bersih; handler global `Ctrl+C` (kapan saja) & `Ctrl+D` (input kosong); `/quit`, `/exit`, `/q` langsung keluar bahkan saat agent sedang sibuk; petunjuk keluar tampil di footer & notice.
- `run-repl.js`: handler `SIGINT` menutup readline bersih.

### 3. Audit menyeluruh & perbaikan 12 bug (`c9bc3f7`)
- `security.js`: fix SSRF false-positive pada domain publik awalan `fc`/`fd` (`fda.gov`, `fdroid.org`).
- `fs-tools.js`: `write_file` auto-mkdir; `edit_file` pakai replacer callback (anti korupsi `$&`/`$$`/`$1`) & tolak `old_string` kosong; `read_file` tolak direktori; `glob` normalisasi `./`; `grep` file tunggal pakai path relatif.
- `openai-client.js`: flush buffer SSE akhir, filter lubang sparse `tool_calls`, tangkap error JSON `200 OK` & SSE `evt.error`.
- `run-turn.js` & `agent-session.js`: fallback `call.id` kosong, reset `usage` saat `resume()`, paksa save saat `undo()`.
- `web-client.js`: batas baca body 2 MB + cancel stream pada redirect/error.
- `stdio-mcp-manager.js`: listener `stdin.on('error')` (anti uncaught `EPIPE`).
- `os-sandbox.js`: bunuh process group (`SIGTERM` → `SIGKILL`) saat timeout.
- `args.js`, `entry.js`, `tui-entry.js`, `components.jsx`, `run-repl.js`, `slash-commands.js`: `--help`/`-h`, `--version`/`-v`, `--flag=value`, cegah huruf `Ctrl`/`Meta` nyasar di `TextInput` (+ `Ctrl+U`), validasi `/sandbox <arg>`, dan REPL announce tool sekali setelah nama lengkap.
- Test: `Tester/test_agentcli_edgecases.mjs` — seluruh 11 suite lulus (0 pelanggaran DDD).

### 4. Roadmap Migrasi Rust dicatat
- Dokumen proyek baru: `second_brain/2_Projects/P01_agentcli-rust-migration.md` (prasyarat toolchain, kontrak kompatibilitas, pemetaan DDD & crate, roadmap 4 tahap).
