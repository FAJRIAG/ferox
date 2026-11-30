# P02 — Pematangan `agentcli` ke Daily-Driver (`v0.2.0`)

- **Status**: Completed & Live (`agentcli v0.2.0`, 5.3 MB native binary)
- **Tanggal**: 2026-11-30
- **Workspace**: `Proyek/agentcli-rs/`

---

## Ringkasan Peningkatan (MVP `v0.1.0` → Daily-Driver `v0.2.0`)

### 1. Persistensi Preferensi & Izin Granular
- [x] `ConfigStorePort` (`domain/ports.rs`) + `FileConfigStore` (`infrastructure/config/file_config_store.rs`):
  - `~/.config/agentcli/config.json`: menyimpan `provider`, `model`, `sandbox`, `mode`, dan `autoCompactPct` (flag CLI eksplisit tetap menang).
  - `~/.config/agentcli/permissions.json` + override `<cwd>/.agentcli/permissions.json`: aturan `allow`/`deny` berbasis prefix & wildcard (`cargo *`, `rm -rf *`, `git push --force*`) — `deny` selalu menang atas `allow`.
  - `~/.config/agentcli/history.txt`: menyimpan hingga 200 prompt terakhir (aman untuk prompt multi-baris via JSON-line encoding).

### 2. Ketahanan Agent & Tool Lebih Pintar
- [x] **HTTP Auto-Retry + Exponential Backoff** (`openai_client.rs`): mencoba ulang otomatis hingga 3× untuk `408`/`429`/`500`/`502`/`503`/`504` dan gangguan jaringan (mematuhi header `Retry-After`) sambil mengirim `TurnEvent::Status` live ke UI.
- [x] **Auto-Compact Otomatis** (`run_turn.rs` + `usage.rs`): memetakan kapasitas context window per keluarga model (`128k`/`200k`/`1M`) dan memadatkan riwayat otomatis saat penggunaan melewati ambang batas (`>= 80%`).
- [x] **Eksekusi Paralel Tool Read-Only** (`run_turn.rs` + `tool_registry.rs`): menjalankan multi tool call read-only (`read_file`, `list_dir`, `glob`, `grep`, `skill`, `web_fetch`, `web_search`) secara konkuren via `futures_util::future::join_all` tanpa dependensi `tokio` di layer Application.
- [x] **`.gitignore`-aware `glob`/`grep`/`@file`** (`fs_tools.rs`): memakai crate `ignore::WalkBuilder` (standar `ripgrep`).
- [x] **Resilient `edit_file`** (`fs_tools.rs`): fallback pencocokan baris toleran spasi/indentasi khusus saat tepat 1 blok unik cocok (mempertahankan indentasi asli file).
- [x] **Slash command baru**: `/diff [staged]`, `/copy` (clipboard OS), `/config`.

### 3. TUI Daily-Driver (`ratatui` + `crossterm`)
- [x] **Input multi-baris dinamis (`Shift+Enter` / `Alt+Enter` / `Ctrl+J`) & Bracketed Paste** (`EnableBracketedPaste`).
- [x] **Prompt history persisten (`↑`/`↓`)** + navigasi kursor lintas baris.
- [x] **Mouse wheel scroll** (`EnableMouseCapture`) untuk riwayat chat & modal picker.
- [x] **Autocomplete `@file` popup** (ketik `@...` untuk mencari & menyisipkan path file workspace patuh `.gitignore`).
- [x] **Unified Interactive Picker Modal** untuk `/model`, `/resume`, `/undo`, dan `/skills`.
- [x] **Syntax highlighting ringan** di dalam blok kode ```` ```lang ```` (Rust, JS/TS, Python, Bash, JSON, TOML/YAML, Go, SQL).
- [x] **Context-window pressure gauge** (`~1.3k/128.0k (1%)`) di top bar dengan indikator warna hijau/kuning/merah.

### 4. Kualitas & CI/CD
- [x] GitHub Actions CI (`.github/workflows/ci.yml`) untuk Linux & macOS (`cargo test`, `cargo clippy -- -D warnings`, `cargo build --release`, dan `Tester/test_agentcli_rs_parity.mjs`).
- [x] Verifikasi penuh: `cargo test` (7/7), `cargo clippy --all-targets -- -D warnings` (0 warning), `test_agentcli_rs_parity.mjs` (50 file `.rs`, 0 pelanggaran DDD).
