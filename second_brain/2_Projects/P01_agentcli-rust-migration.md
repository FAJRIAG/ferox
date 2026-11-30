# P01 — Migrasi `agentcli` ke Rust (`agentcli-rs`)

- **Status**: Planned (menunggu instalasi toolchain Rust)
- **Dibuat**: 2026-11-30
- **Referensi Arsitektur**: `second_brain/4_Resources/agentcli_architecture_ddd.md`
- **Target Workspace**: `Proyek/agentcli-rs/` (paralel terhadap `Proyek/agentcli/` sampai parity 100%)

---

## 1. Tujuan & Nilai Tambah

Memigrasikan `agentcli` dari Node.js ESM + React/Ink ke **Rust** sambil mempertahankan 100% arsitektur **Clean Architecture + DDD 4-lapisan** dan kompatibilitas penuh dengan seluruh data/konfigurasi yang ada.

- **Single native binary**: distribusi cukup 1 executable (`agentcli` / `agentcli-tui`), tanpa ketergantungan Node.js/npm.
- **Startup instan & memori rendah**: startup ~10 ms, cocok dipanggil berulang di script/CI (`-p`).
- **TUI lebih stabil**: `ratatui` + `crossterm` berjalan smooth tanpa flicker atau batasan `<Static>` Ink.
- **Type-safety ketat**: kontrak port (`trait`) dan seluruh protokol OpenAI/MCP divalidasi saat compile.

---

## 2. Prasyarat Lingkungan

Status mesin saat ini: `rustc` dan `cargo` belum terpasang.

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
- [ ] Inisialisasi `Proyek/agentcli-rs/` (`Cargo.toml` + struktur 4 lapisan DDD).
- [ ] Port seluruh `src/domain/` + unit test `cargo test` (100% murni tanpa I/O).
- [ ] Implementasi `providers`, `openai_client` (non-stream JSON toleran noise, SSE streaming `content` + `reasoning_content` + `tool_calls` + `usage`, `/models`).
- [ ] Implementasi `AgentSession`, `run_turn`, `build_system`, dan mode headless (`-p`).
- **DoD**: `agentcli-rs -p "..."` lulus terhadap HTTP stub server (streaming & non-streaming).

### Tahap 2 — 10 Tools + Sandbox OS + MCP Stdio
- [ ] Implementasi `fs_tools` (`read_file`, `write_file` auto-mkdir, `edit_file` literal replace + LCS diff preview, `list_dir`, `glob`, `grep`).
- [ ] Implementasi `web_client` (`web_fetch` max 2MB + HTML→text + redirect SSRF guard, `web_search` DDG/JSON).
- [ ] Implementasi `os_sandbox` (async `tokio::process::Command` streaming stdout/stderr + process-group kill saat timeout + macOS Seatbelt / Linux `bwrap` + env sanitization).
- [ ] Implementasi `file_skill_repo` + `project_context` + `stdio_mcp_manager` (JSON-RPC 2.0).
- **DoD**: seluruh kontrak test tools, SSRF, sandbox macOS Seatbelt, dan fake MCP server lulus.

### Tahap 3 — Persistensi Sesi, Checkpoint/Undo, Stats/Compact, & REPL
- [ ] Implementasi `file_session_repo` (JSON format identik, prune 50, anti path-traversal) & `file_checkpoint_repo` (snapshot sebelum write/edit, cascade `/undo`).
- [ ] Implementasi `slash_commands`, `compact_history`, dan `interfaces/repl.rs` (`rustyline` + pipe non-TTY drain bersih).
- **DoD**: file sesi & checkpoint yang dibuat versi Node.js dapat di-`/resume` dan di-`/undo` oleh versi Rust (dan sebaliknya).

### Tahap 4 — TUI `ratatui` + Parity Test + Cutover
- [ ] Implementasi TUI `ratatui` + `crossterm`: header, notice, scrollable history, `StreamingBlock`, live `ActivityPanel` (spinner + fase + ronde + elapsed timer + live reasoning + live `run_bash` output), `ConfirmDialog` (`y`/`n`), `ModelPicker` (↑/↓ + filter live + nomor + literal ID), mode `auto`/`confirm` (`Shift+Tab`), keluar bersih (`Ctrl+C`, `Ctrl+D`, `/quit`, `/exit`, `/q`).
- [ ] Audit batas lapisan DDD (script/clippy lint/crate boundary).
- [ ] Uji PTY penuh & cross-verify semua skenario di `Tester/`.
- [ ] Opsional: relink global binary `agentcli` ke hasil `cargo build --release` setelah parity 100%.

---

## 6. Risiko & Mitigasi

- **Kompleksitas TUI `ratatui` (scrollback & wrapping teks panjang)**: gunakan mode inline viewport atau dedicated history buffer dengan `Paragraph::wrap` dan uji di PTY nyata (`script`).
- **Divergensi perilaku antara Node.js dan Rust selama migrasi**: jadikan skenario di `Tester/test_agentcli_*.mjs` sebagai spesifikasi perilaku (black-box contract tests terhadap binary `agentcli-rs`).
- **Ketergantungan OpenSSL sistem**: pakai `reqwest` dengan `rustls-tls` agar binary portabel tanpa bergantung library OpenSSL host.
