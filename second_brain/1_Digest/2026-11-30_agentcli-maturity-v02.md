# Digest Sesi — Pematangan `agentcli` ke `v0.2.0` (Daily-Driver)

- **Tanggal**: 2026-11-30
- **Proyek Terkait**: `second_brain/2_Projects/P02_agentcli-maturity-v02.md`
- **Status**: Selesai & live di `/opt/homebrew/bin/agentcli`

## Ringkasan Kerja

1. **Cutover penuh dari Node.js ke Rust**:
   - Mengarahkan `/opt/homebrew/bin/agentcli` & `agentcli-tui` ke binary native Rust dan mencabut `npm link` lama.
   - Memperbarui `AGENTS.md` agar `Proyek/agentcli-rs/` menjadi workspace standar tunggal.
2. **Peningkatan UX & Stabilitas TUI**:
   - Menambahkan hero dashboard, popup `/`, popup `@file`, input multi-baris + bracketed paste, prompt history persisten (`↑`/`↓`), mouse wheel scroll, picker interaktif untuk `/model`/`/resume`/`/undo`/`/skills`, syntax highlighting blok kode, context-window pressure gauge, pembatalan instan via `Esc` + RAII process-group cleanup, serta cetak `--resume <id>` saat `/q`.
3. **Ketahanan Agent & Tools**:
   - HTTP auto-retry/backoff (`429`/`5xx` + `Retry-After`), auto-compact saat konteks >= 80%, eksekusi paralel untuk tool read-only (`join_all`), `.gitignore`-aware `glob`/`grep` (`ignore` crate), `edit_file` toleran spasi unik, persistensi `config.json` & `permissions.json`, serta `/diff`, `/copy`, `/config`.
4. **CI & Verifikasi**:
   - Menambah `.github/workflows/ci.yml`.
   - `cargo test`: **7/7 lulus**; `cargo clippy --all-targets -- -D warnings`: **0 warning**; `cargo build --release`: **5.3 MB** (`agentcli 0.2.0`); `Tester/test_agentcli_rs_parity.mjs`: **PASS** (50 file `.rs`, 0 pelanggaran DDD, HTTP 429 retry, config persisten, dan uji PTY penuh).
