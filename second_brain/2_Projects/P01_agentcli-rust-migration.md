# P01 — Migrasi `agentcli` ke Rust (`agentcli-rs`)

- **Status**: Completed & Live (cutover penuh ke Rust; `/opt/homebrew/bin/agentcli` & `agentcli-tui` mengarah ke binary Rust; Node.js diarsipkan)
- **Dibuat**: 2026-11-30
- **Diselesaikan**: 2026-11-30
- **Referensi Arsitektur**: `second_brain/4_Resources/agentcli_architecture_ddd.md`
- **Target Workspace**: `Proyek/agentcli-rs/` (workspace aktif utama)

---

## 1. Tujuan & Nilai Tambah

Memigrasikan `agentcli` dari Node.js ESM + React/Ink ke **Rust** sambil mempertahankan 100% arsitektur **Clean Architecture + DDD 4-lapisan** dan kompatibilitas penuh dengan seluruh data/konfigurasi yang ada.

- **Single native binary**: distribusi cukup 1 executable (`agentcli` / `agentcli-tui`), tanpa ketergantungan Node.js/npm.
- **Startup instan & memori rendah**: startup ~10 ms, cocok dipanggil berulang di script/CI (`-p`).
- **TUI lebih stabil**: `ratatui` + `crossterm` berjalan smooth tanpa flicker atau batasan `<Static>` Ink.
- **Type-safety ketat**: kontrak port (`trait`) dan seluruh protokol OpenAI/MCP divalidasi saat compile.

---

## 2. Prasyarat Lingkungan

Status mesin saat ini: **Terpenuhi** (`rustc 1.100.1`, `cargo 1.100.1`, `clippy`, `rustfmt` terpasang melalui `rustup` di `$HOME/.cargo/bin`).

```bash
# Opsi 1 (resmi)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Opsi 2 (Homebrew macOS)
brew install rustup && rustup-init
```

Verifikasi prasyarat:
```bash
rustc --version && cargo --version
```

---

## 3. Kontrak Kompatibilitas (Wajib 100% Sama)

Versi Rust **wajib** membaca/menulis format yang identik dengan versi Node.js agar transisi mulus tanpa migrasi data:

- **Konfigurasi & State**: `~/.config/agentcli/` dengan override `AGENTCLI_HOME`:
  - `sessions/<id>.json`
  - `checkpoints/<sessionId>.json`
  - `mcp.json` (+ override proyek `<cwd>/.agentcli/mcp.json`)
  - `skills/<nama>/SKILL.md` (prioritas: `<cwd>/skills` > `<cwd>/.agentcli/skills` > `~/.config/agentcli/skills` > bundled)
- **CLI Flags & Env**: `--provider`, `--model`, `--api-key`, `--base-url`, `-p/--prompt`, `-y/--yes`, `--repl`, `--no-stream`, `-r/--resume [ref]`, `--sandbox`, `-h/--help`, `-v/--version`, `AGENT_PROVIDER`, `AGENTCLI_HOME`, `AGENTCLI_SANDBOX`, `AGENTCLI_SEARCH_URL`, serta seluruh env key provider (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, dll.).
- **Slash Commands**: `/help`, `/model [f|id]`, `/skills [nama]`, `/mcp [reload]`, `/sandbox [on|off]`, `/sessions`, `/resume [no|id]`, `/checkpoints`, `/undo [no]`, `/stats`, `/cost`, `/compact [fokus]`, `/clear`, `/quit`, `/exit`, `/q`.
- **10 Built-in Tools**: `read_file`, `write_file`, `edit_file`, `list_dir`, `glob`, `grep`, `run_bash`, `skill`, `web_fetch`, `web_search` + MCP tools `mcp__<server>__<tool>`.

---

## 4. Pemetaan Stack & Arsitektur DDD (Node.js → Rust)

```
Proyek/agentcli-rs/
├── Cargo.toml
└── src/
    ├── domain/                 # Pure Rust (tanpa tokio/fs/net/tui)
    │   ├── ports.rs            # Traits: LlmPort, SessionRepo, CheckpointStore, McpGateway, TurnObserver
    │   ├── conversation/       # message.rs, session.rs, usage.rs
    │   ├── policy/             # diff.rs, glob.rs, html.rs, security.rs
    │   └── skill.rs            # frontmatter parser + catalog formatter
    ├── application/            # Use cases generik berbasis trait ports
    │   ├── agent_session.rs    # Aggregate Root AgentSession
    │   ├── run_turn.rs         # Agent loop tunggal + TurnObserver events
    │   ├── slash_commands.rs   # Dispatcher slash command tunggal
    │   ├── compact_history.rs  # /compact
    │   ├── system_prompt.rs    # build_system()
    │   └── tool_registry.rs    # TOOL_DEFS + execute_tool()
    ├── infrastructure/         # Adapter konkret I/O, HTTP, OS, Child Process
    │   ├── config/             # paths.rs, providers.rs
    │   ├── llm/                # openai_client.rs (reqwest + SSE + reasoning + tool_calls)
    │   ├── persistence/        # file_session_repo.rs, file_checkpoint_repo.rs
    │   ├── skills/             # file_skill_repo.rs, project_context.rs
    │   ├── tools/              # fs_tools.rs, web_client.rs, os_sandbox.rs
    │   └── mcp/                # stdio_mcp_manager.rs (JSON-RPC 2.0)
    └── interfaces/             # Delivery & Composition Root
        ├── cli/                # args.rs (clap), container.rs, main.rs
        ├── headless.rs         # stdout jawaban, stderr progres
        ├── repl.rs             # rustyline
        └── tui/                # ratatui + crossterm (app.rs, ui.rs, picker.rs)
```

### Crate Pilihan (Minimal & Teruji)

| Kebutuhan | Crate Rust |
|---|---|
| Async runtime | `tokio` (`rt-multi-thread`, `macros`, `process`, `io-util`, `time`, `signal`) |
| CLI argument parser | `clap` (`derive`) |
| HTTP & SSE streaming | `reqwest` (`rustls-tls`, `stream`, `json`), `futures-util` |
| Serialisasi JSON | `serde`, `serde_json` |
| TUI | `ratatui`, `crossterm` |
| REPL interaktif | `rustyline` |
| Regex, Glob, Walk, Diff | `regex`, `globset`, `walkdir`, `similar` |
| Error handling | `thiserror`, `anyhow` |

---

## 5. Roadmap Migrasi Bertahap (4 Tahap)

### Tahap 1 — Fondasi DDD + LLM + Headless (`-p`)
- [x] Inisialisasi `Proyek/agentcli-rs/` (`Cargo.toml` + struktur 4 lapisan DDD).
- [x] Port seluruh `src/domain/` + unit test `cargo test` (100% murni tanpa I/O).
- [x] Implementasi `providers`, `openai_client` (non-stream JSON toleran noise, SSE streaming `content` + `reasoning_content` + `tool_calls` + `usage`, `/models`).
- [x] Implementasi `AgentSession`, `run_turn`, `build_system`, dan mode headless (`-p`).
- **DoD**: `agentcli-rs -p "..."` lulus terhadap HTTP stub server (streaming & non-streaming).

### Tahap 2 — 10 Tools + Sandbox OS + MCP Stdio
- [x] Implementasi `fs_tools` (`read_file`, `write_file` auto-mkdir, `edit_file` literal replace + LCS diff preview, `list_dir`, `glob`, `grep`).
- [x] Implementasi `web_client` (`web_fetch` max 2MB + HTML→text + redirect SSRF guard, `web_search` DDG/JSON).
- [x] Implementasi `os_sandbox` (async `tokio::process::Command` streaming stdout/stderr + process-group kill saat timeout + macOS Seatbelt / Linux `bwrap` + env sanitization).
- [x] Implementasi `file_skill_repo` + `project_context` + `stdio_mcp_manager` (JSON-RPC 2.0).
- **DoD**: seluruh kontrak test tools, SSRF, sandbox macOS Seatbelt, dan fake MCP server lulus.

### Tahap 3 — Persistensi Sesi, Checkpoint/Undo, Stats/Compact, & REPL
- [x] Implementasi `file_session_repo` (JSON format identik, prune 50, anti path-traversal) & `file_checkpoint_repo` (snapshot sebelum write/edit, cascade `/undo`).
- [x] Implementasi `slash_commands`, `compact_history`, dan `interfaces/repl.rs` (`rustyline` + pipe non-TTY drain bersih).
- **DoD**: file sesi & checkpoint yang dibuat versi Node.js dapat di-`/resume` dan di-`/undo` oleh versi Rust (dan sebaliknya).

### Tahap 4 — TUI `ratatui` + Parity Test + Cutover
- [x] Implementasi TUI `ratatui` + `crossterm`: header, notice, scrollable history, `StreamingBlock`, live `ActivityPanel` (spinner + fase + ronde + elapsed timer + live reasoning + live `run_bash` output), `ConfirmDialog` (`y`/`n`), `ModelPicker` (↑/↓ + filter live + nomor + literal ID), mode `auto`/`confirm` (`Shift+Tab`), keluar bersih (`Ctrl+C`, `Ctrl+D`, `/quit`, `/exit`, `/q`).
- [x] Audit batas lapisan DDD (`Tester/test_agentcli_rs_parity.mjs` — 49 file `.rs`, 0 pelanggaran).
- [x] Uji PTY penuh & cross-verify semua skenario di `Tester/`.
- [x] Relink global binary `/opt/homebrew/bin/agentcli` & `/opt/homebrew/bin/agentcli-tui` ke `Proyek/agentcli-rs/target/release/agentcli` dan cabut `npm link` Node.js lama.

---

## 6. Risiko & Mitigasi

- **Kompleksitas TUI `ratatui` (scrollback & wrapping teks panjang)**: gunakan mode inline viewport atau dedicated history buffer dengan `Paragraph::wrap` dan uji di PTY nyata (`script`).
- **Divergensi perilaku antara Node.js dan Rust selama migrasi**: jadikan skenario di `Tester/test_agentcli_*.mjs` sebagai spesifikasi perilaku (black-box contract tests terhadap binary `agentcli-rs`).
- **Ketergantungan OpenSSL sistem**: pakai `reqwest` dengan `rustls-tls` agar binary portabel tanpa bergantung library OpenSSL host.

---

## 7. Hasil Verifikasi & Metrik (2026-11-30)

- **Binary release**: `Proyek/agentcli-rs/target/release/agentcli` — **4.9 MB** (single native macOS aarch64 binary, 0 runtime dependencies).
- **Kecepatan startup (`--version`, median 10 run)**: Rust **3.5 ms** vs Node.js **39.3 ms** (**>11× lebih cepat**).
- **Rust test & lint**:
  - `cargo test`: **6/6 lulus** (domain policies/parsers, OpenAI payload parser, FS tools + checkpoint/undo, macOS Seatbelt + process-group timeout, dan in-memory DI `AgentSession`/`run_turn`/`slash_commands`).
  - `cargo clippy --all-targets -- -D warnings`: **0 error, 0 warning**.
- **Black-box parity & DDD audit**:
  - `node Tester/test_agentcli_rs_parity.mjs`: **PASS** — 49 file `.rs` diaudit (0 pelanggaran batas lapisan DDD), headless SSE + fake MCP, REPL + checkpoint/undo/compact/sandbox, interop JSON sesi dua arah **Rust → Node → Rust**, serta uji TUI `ratatui` di PTY nyata (`/quit` & `Ctrl+C`).
  - `node Tester/test_agentcli_architecture.mjs`: **PASS** — 34 file Node.js tetap utuh dengan 0 pelanggaran.
