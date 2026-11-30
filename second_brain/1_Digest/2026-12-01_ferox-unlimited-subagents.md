# Digest — 2026-12-01 — Unlimited Tool Rounds & Native Subagents (`ferox v0.2.6`)

## Ringkasan Perubahan
- **Unlimited Tool Rounds by Default (`max_rounds = 0`)**:
  - `MAX_TOOL_ROUNDS` di `Proyek/ferox/src/application/run_turn.rs` dan default di `AgentSession::new` (`agent_session.rs`) diset ke `0` (unlimited), tanpa menghentikan agen di tengah pekerjaan panjang (`25` maupun `200` ronde).
  - Pengaman tetap aktif: `MAX_IDENTICAL_ERROR_STREAK = 4` (hentikan loop bila tool gagal identik 4x berturut-turut), pembatalan `Esc`, auto-compaction tengah giliran saat tekanan konteks `>= 80%`, serta batas eksplisit via `FEROX_MAX_ROUNDS` atau `maxRounds` di `config.json`.
  - TUI (`ui.rs`, `app.rs`), REPL (`repl.rs`), Headless (`headless.rs`), dan `/config` (`slash_commands.rs`) menyesuaikan tampilan ronde agar tidak mencetak `/0` saat unlimited.
- **Perbaikan Auto-Compaction Multi-Turn (`compact_history.rs`)**:
  - Saat percakapan sudah memiliki beberapa turn dan turn aktif berada di tengah tool loop panjang (`in_tool_turn`) melewati `normal_split`, pemotongan kini mundur di `asst_tool_indices` (menjaga goal user aktif `mid_turn_user_goal` + 8 ronde tool terakhir) agar urutan `system -> user -> assistant(tool_calls) -> tool` tetap valid.
- **Native Tool `subagent` (`Proyek/ferox/src/application/subagent.rs`)**:
  - Menambah tool ke-11 (`subagent` dengan `role`: `explorer`, `reviewer`, `worker`, plus `skill` opsional) pada `builtin_tool_defs()` di `tool_registry.rs`, `message.rs` (`summarize_tool_args`), `build_system_prompt.rs`, dan `/help` di `slash_commands.rs`.
  - Anti-rekursi: `subagent_tool_defs()` mengecualikan tool `subagent` di dalam konteks subagent.
  - `explorer` & `reviewer` bersifat read-only dan dijalankan paralel via `join_all` di `run_turn.rs`.
  - `worker` berjalan serial dengan proteksi checkpoint `/undo` (`before_write`), konfirmasi/sandbox, live progress streaming (`ToolOutput`), mid-loop compaction (`SUBAGENT_COMPACT_PCT = 80`), dan batas error berulang (`SUBAGENT_ERR_STREAK_CAP = 4`).
  - Seluruh token subagent (`UsageRecord`) diakumulasi ke statistik usage parent.

## Validasi & Release (`v0.2.6`)
- `cargo test --all-targets`: `7 passed; 0 failed` (termasuk uji 45 ronde unlimited, batas eksplisit `max_rounds = 3`, guard 4x error identik, `CompactStubLlm` mid-turn compact, serta suite paralel & worker `subagent`).
- `cargo clippy --all-targets -- -D warnings`: lulus tanpa peringatan (`0 warnings`).
- `cargo build --release`: selesai (`release` profile), `/opt/homebrew/bin/ferox --version` → `ferox 0.2.6`.
- `node Tester/test_ferox_parity.mjs`: `PASS` (`56 .rs files audited, 0 DDD violations`).
