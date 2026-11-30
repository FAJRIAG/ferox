# Digest — 2026-11-30 — 20 Built-in Expert Skills & Integrasi Native `skills.sh`

## Ringkasan Perubahan
- **20 Built-in Expert Skills** tertanam langsung ke binary Rust (`Proyek/agentcli-rs/skills/*/SKILL.md` → `include_str!` di `file_skill_repo.rs`, total 1.237 baris playbook tingkat Principal/Staff Engineer):
  - **Core & Architecture**: `architecture-ddd`, `planning-spec`, `codebase-scout`, `api-design`, `database-sql`, `frontend-ui`, `ai-agent-engineering`
  - **Quality, Debugging & Concurrency**: `debugging`, `code-review`, `tdd-testing`, `refactor-clean`, `concurrency-async`, `performance`, `security-audit`
  - **Delivery, Ops & Lifecycle**: `git-workflow`, `ci-cd-devops`, `observability-sre`, `migration-upgrade`, `long-jobs`, `documentation`
- **Auto-Trigger Hemat Token**: `build_system_prompt.rs` hanya menyisipkan katalog singkat (`name: description <= 200 char`) ke system prompt dan mengarahkan agent memanggil tool `skill` terlebih dahulu saat tugas cocok; isi penuh playbook dimuat *on-demand*.
- **Integrasi Native `https://www.skills.sh/` (tanpa Node/`npx`)**:
  - Auto-discovery direktori standar `skills.sh`: `<cwd>/.agents/skills/` dan `~/.agents/skills/` (prioritas override lokal > proyek `.agents` > proyek `.agentcli` > global `~/.agents` > global `~/.config/agentcli` > 20 built-in).
  - `/skills` (picker interaktif dengan kotak pencarian & badge `[built-in]` / `[lokal]`), `/skills find <kata>` (pencarian live `skills.sh` + tekan `Enter` untuk install langsung di TUI), `/skills add <owner/repo[/skill]> [-g]`, `/skills remove <nama> [-g]`.

## Verifikasi
- `cargo test`: **7/7 lulus** (memverifikasi ke-20 built-in expert skills, kedalaman isi `>= 45` baris + struktur `##`, deskripsi `<= 200` char, override lokal, `skills.sh` spec parser & slash commands).
- `cargo clippy --all-targets -- -D warnings`: **0 error, 0 warning**.
- `cargo build --release`: binary **5.5 MB** di `Proyek/agentcli-rs/target/release/agentcli` (symlink aktif di `/opt/homebrew/bin/agentcli` & `agentcli-tui`).
- `node Tester/test_agentcli_rs_parity.mjs`: **PASS** (52 file `.rs`, 0 pelanggaran DDD, 0 hardcode).
