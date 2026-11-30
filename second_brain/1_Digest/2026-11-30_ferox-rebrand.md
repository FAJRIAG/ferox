# Digest — 2026-11-30 — Rebranding Total 100% Bersih ke `ferox` (Fe₂O₃)

## Makna & Identitas
- **`ferox`** (*Fe* = Ferrum/Besi no. 26 + *Ox* = Oksida → **Fe₂O₃**, rumus kimia warna merah **Planet Mars** sekaligus arti harfiah **Rust**, ditambah makna Latin *ferox* = cepat & tangguh).

## Cakupan Rebranding (100% Bersih Tanpa Sisa Alias)
- **Workspace & Crate**: `Proyek/agentcli-rs/` → `Proyek/ferox/` (`Cargo.toml` package & binary `ferox`).
- **Global CLI Symlinks**: `/opt/homebrew/bin/agentcli` & `agentcli-tui` dihapus; diganti `/opt/homebrew/bin/ferox` & `/opt/homebrew/bin/ferox-tui` → `Proyek/ferox/target/release/ferox`.
- **Konfigurasi & Env Vars**: `~/.config/ferox/`, `.ferox/` (per-proyek), `FEROX_HOME`, `FEROX_PROVIDER`, `FEROX_SANDBOX`, `FEROX_RETRY_BASE_MS`, `FEROX_SEARCH_URL`, `FEROX_SKILLS_API` (tetap mendukung `.agents/skills/` & `~/.agents/skills/` untuk ekosistem `skills.sh`).
- **TUI & Setup Wizard**: Top bar `◆ ferox v0.2.0`, Welcome Hero Banner monogram **`F`** gradasi Mars-Oxide + `F E R O X · Fe₂O₃ · Rust Native`, Setup Wizard `◆ ferox v0.2.0 (Fe₂O₃) — Setup Awal`.
- **Test, CI, & Rules**: `Tester/test_ferox_parity.mjs`, `.github/workflows/ci.yml`, `AGENTS.md`, `.cursor/rules.mdc`, `.windsurf/rules.md`, `.claude/CLAUDE.md`, `.antigravity/rules.md`, `second_brain/4_Resources/ferox_architecture_ddd.md`.
