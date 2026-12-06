# Arsitektur Clean + Domain-Driven Design (DDD) — `ferox` (Rust)

Dokumen ini mendefinisikan batas lapisan, Bounded Context, kontrak Port/Adapter, serta aturan
dependensi untuk `Proyek/ferox` (sebelumnya `agentcli` JS — dimigrasi penuh ke Rust pada `v0.2.0`).

## 1. Gambaran Besar & Dependency Rule

`ferox` disusun dalam **4 lapisan konsentris** (Clean Architecture + DDD) dengan arah dependensi
ketat menuju dalam (**Dependency Inversion**):

```mermaid
flowchart TB
  subgraph L4["Layer 4: Interfaces (Delivery & Composition Root)"]
    ENTRY["cli/entry.rs (router: setup/reset/headless/TUI/REPL)"]
    CR["cli/container.rs (Composition Root)"]
    ARGS["cli/args.rs · cli/setup.rs"]
    REPL["repl.rs"]
    TUI["tui/app.rs · tui/ui.rs"]
    HDL["headless.rs"]
  end

  subgraph L2["Layer 2: Application (Use Cases — 0 I/O langsung, 0 UI)"]
    SES["agent_session.rs (Aggregate Root)"]
    TURN["run_turn.rs (Unified Agent Loop)"]
    CMD["slash_commands.rs (Unified Commands)"]
    CMP["compact_history.rs"]
    PRM["build_system_prompt.rs"]
    REG["tool_registry.rs"]
    SUB["subagent.rs"]
  end

  subgraph L3["Layer 3: Infrastructure (Adapters & I/O)"]
    CFG["config/{paths,providers,file_config_store}.rs"]
    LLM["llm/openai_client.rs"]
    PER["persistence/{file_session_repo,file_checkpoint_repo}.rs"]
    SKR["skills/{file_skill_repo,project_context,skills_sh_registry}.rs"]
    TLS["tools/{fs_tools,web_client,os_sandbox}.rs"]
    MCP["mcp/stdio_mcp_manager.rs"]
    UPD["updater/github_updater.rs"]
  end

  subgraph L1["Layer 1: Domain (Murni — 0 I/O, 0 network, 0 UI)"]
    DCON["conversation/{message,session,usage}.rs"]
    DPOL["policy/{diff,glob,html,security}.rs"]
    DSKL["skill.rs · update.rs"]
    DPRT["ports.rs (Kontrak Port)"]
  end

  ENTRY --> REPL & TUI & HDL
  REPL & TUI & HDL --> CR
  REPL & TUI & HDL --> TURN & CMD
  CR --> SES & REG
  CR --> CFG & LLM & PER & SKR & TLS & MCP & UPD
  SES & TURN & CMD & CMP & PRM & REG & SUB --> DCON & DPOL & DSKL & DPRT
  LLM & PER & SKR & TLS & MCP & UPD --> DCON & DPOL & DSKL
```

### Aturan Dependensi (Ditegakkan Otomatis)
Aturan berikut diaudit secara statis oleh `Tester/test_ferox_parity.mjs`:

| Lapisan | Boleh Mengimpor | Dilarang Mengimpor |
|---|---|---|
| `src/domain/**` | `domain/**` + std pure (`serde`, `regex`, `globset`, `similar`, `url`) | `tokio`, `reqwest`, `std::fs`, `std::process`, `ratatui`, `crossterm`, `rustyline`, `application/`, `infrastructure/`, `interfaces/` |
| `src/application/**` | `domain/**`, `application/**` | `tokio`, `reqwest`, `std::fs`, `std::process`, `ratatui`, `crossterm`, `rustyline`, `infrastructure/`, `interfaces/` |
| `src/infrastructure/**` | `domain/**`, `infrastructure/**`, crate I/O & HTTP | `ratatui`, `crossterm`, `rustyline`, `application/`, `interfaces/` |
| `src/interfaces/**` | Semua lapisan (Composition Root + Delivery) | — |

---

## 2. Peta Bounded Context & Struktur Direktori

```
Proyek/ferox/
├── Cargo.toml                    # binary `ferox` (+ profile.release LTO/strip)
├── skills/                       # 20 built-in expert skills (SKILL.md)
├── tests/parity_tests.rs         # uji parity & regresi seluruh lapisan
└── src/
    ├── lib.rs                    # pub mod 4 lapisan
    ├── main.rs                   # entry tipis → interfaces::cli::entry::run()
    ├── domain/                   # inti bisnis murni (deterministik, instan diuji)
    │   ├── ports.rs              # kontrak trait: LlmPort, SessionRepoPort, CheckpointPort,
    │   │                         #   FsToolsPort, ShellRunnerPort, WebClientPort, McpGatewayPort,
    │   │                         #   ConfigStorePort, SkillRepoPort, ProjectContextPort,
    │   │                         #   BackgroundSubagentSpawner, UpdaterPort, SharedCheckpoints
    │   ├── conversation/
    │   │   ├── message.rs        # ChatMessage, ToolCall, rollback_turn_to, messages_to_blocks
    │   │   ├── session.rs        # create_session_id, validate_session_id, SessionRecord
    │   │   └── usage.rs          # UsageTracker, MODEL_RATES, estimate_context_window
    │   ├── policy/
    │   │   ├── diff.rs           # diff_text (LCS line diff)
    │   │   ├── glob.rs           # glob_to_regex
    │   │   ├── html.rs           # html_to_text, parse_duckduckgo_html
    │   │   └── security.rs       # PermissionRules, evaluate_bash_permission, is_risky_command,
    │   │                         #   check_sandbox_policy, sanitized_env, validate_url/SSRF
    │   ├── skill.rs              # parse_frontmatter, format_skill_catalog
    │   └── update.rs             # UpdateInfo, UpdateOutcome
    ├── application/              # Orkestrasi Use Case (100% Dependency Injection)
    │   ├── agent_session.rs      # Aggregate Root: invarian sesi aktif (reset/resume/undo)
    │   ├── run_turn.rs           # Use Case tunggal agent loop (REPL + TUI + Headless)
    │   ├── slash_commands.rs     # Dispatcher tunggal slash command (REPL + TUI)
    │   ├── compact_history.rs    # Use case pemadatan konteks (/compact + auto-compact)
    │   ├── build_system_prompt.rs
    │   ├── subagent.rs           # explorer/reviewer (read-only, paralel) + worker (penuh)
    │   └── tool_registry.rs      # builtin_tool_defs + execute_tool/execute_read_only_tool
    ├── infrastructure/           # Implementasi teknis I/O, OS, HTTP, & proses
    │   ├── config/               # paths, providers (preset OpenAI-compatible), FileConfigStore
    │   ├── llm/openai_client.rs  # OpenAiClient (JSON + SSE streaming, retry/backoff, timeout)
    │   ├── persistence/          # FileSessionRepo (~/.config/ferox/sessions), FileCheckpointStore
    │   ├── skills/               # FileSkillRepo (SKILL.md), project_context (AGENTS.md), skills.sh
    │   ├── tools/                # StdFsTools, ReqwestWebClient (anti-SSRF), OsShellRunner
    │   │                         #   (Seatbelt/bwrap/PolicyOnly + process-group SIGKILL)
    │   ├── mcp/stdio_mcp_manager.rs  # klien MCP JSON-RPC 2.0 stdio
    │   └── updater/github_updater.rs # cek release + self-update terverifikasi SHA256
    └── interfaces/               # Lapisan pengiriman (tipis) & Composition Root
        ├── cli/
        │   ├── args.rs           # CliArgs (clap): --provider, --model, -p, --resume, --sandbox, ...
        │   ├── container.rs      # Composition Root: wiring infrastructure -> application
        │   ├── setup.rs          # First-Run Setup Wizard (provider/baseURL/key/model picker)
        │   └── entry.rs          # Router utama (headless / TUI default-TTY / REPL)
        ├── repl.rs               # Adapter rustyline
        ├── headless.rs           # Adapter stdout/stderr untuk `-p`
        └── tui/                  # app.rs (controller ratatui) + ui.rs (presentasional murni)
```

---

## 3. Aggregate Root & Invarian Utama (`AgentSession`)

`AgentSession` (`application/agent_session.rs`) menjaga:

1. **Konsistensi Reset (`/clear`)**: `reset()` selalu me-rebuild system prompt, membuat `sessionId`
   baru (sesi lama di disk tidak tertimpa), mereset `CheckpointPort` ke ID baru, mengosongkan
   `active_skills` & steer queue, dan mereset `UsageTracker`.
2. **Konsistensi Resume (`/resume`, `--resume`)**: pesan `role: "system"` tetap di indeks `0`,
   `cwd` + permissions dipulihkan dari sesi tersimpan, checkpoint di-reset ke ID sesi yang dimuat.
3. **Konsistensi Protokol pada Error**: `run_turn()` memanggil `rollback_turn_to()` saat kegagalan
   API agar tidak pernah ada `assistant(tool_calls)` menggantung tanpa balasan `role: "tool"`.
4. **Satu Jalur Eksekusi**: REPL, TUI, dan Headless seluruhnya mengeksekusi giliran lewat
   `run_turn()` dan berkomunikasi via `TurnEvent` (`ContentDelta`, `ToolStart`, `SubagentProgress`,
   `SteeredUserMessage`, dst.). Slash command juga satu dispatcher: `dispatch_slash_command()`.
5. **Checkpoint Bersama**: `checkpoints` berupa `SharedCheckpoints`
   (`Arc<Mutex<dyn CheckpointPort>>`) sehingga subagent background dapat melaporkan tulisan
   file-nya ke draft checkpoint turn induk (dapat dipulihkan via `/undo`).

---

## 4. Pemetaan Ports & Adapters

| Port (`domain/ports.rs`) | Adapter Produksi (`infrastructure/`) | Uji Isolasi (`tests/parity_tests.rs`) |
|---|---|---|
| `LlmPort` | `llm/openai_client.rs` (`OpenAiClient`) | `StubLlm` (in-memory) |
| `SessionRepositoryPort` | `persistence/file_session_repo.rs` | in-memory `Map` + tmpdir |
| `CheckpointPort` (`SharedCheckpoints`) | `persistence/file_checkpoint_repo.rs` | `FileCheckpointStore::with_dir` tmpdir |
| `FsToolsPort` / `ShellRunnerPort` | `tools/{fs_tools,os_sandbox}.rs` | stub + `exec_direct` nyata di tmpdir |
| `WebClientPort` | `tools/web_client.rs` (anti-SSRF per hop redirect) | stub / `FEROX_SEARCH_URL` |
| `McpGatewayPort` | `mcp/stdio_mcp_manager.rs` | fake MCP stdio server |
| `ConfigStorePort` | `config/file_config_store.rs` | `StubConfig` in-memory |
| `SkillRepoPort` / `SkillRegistryPort` / `ProjectContextPort` | `skills/*` | stub |
| `BackgroundSubagentSpawner` | `interfaces/tui/app.rs` (`TuiBgSubagentSpawner`) | stub spawner |
| `UpdaterPort` | `updater/github_updater.rs` | `StubUpdater` |

---

## 5. Panduan Menambah Fitur Baru

- **Kebijakan/aturan murni baru** (mode izin, pola risky, parser): tambahkan di `src/domain/` —
  tidak perlu mock OS/network saat menguji.
- **Slash command baru**: tambahkan sekali di `src/application/slash_commands.rs` → otomatis
  tersedia di REPL dan TUI (daftarkan juga di `SLASH_COMMANDS` untuk autocomplete).
- **Tool bawaan baru**:
  1. Implementasikan adapter I/O di `src/infrastructure/tools/`.
  2. Tambahkan trait/port bila perlu di `src/domain/ports.rs`.
  3. Daftarkan skema & case di `src/application/tool_registry.rs`.
  4. Sambungkan di Composition Root `src/interfaces/cli/container.rs`.
- **Antarmuka baru** (mis. HTTP server / Web UI / Telegram bot): buat folder baru di
  `src/interfaces/<nama>/` yang memanggil `create_agent_session()`, `dispatch_slash_command()`,
  dan `run_turn()` tanpa menyentuh `domain/`, `application/`, maupun `infrastructure/`.

---

## 6. Validasi Wajib Setelah Perubahan

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cd Proyek/ferox && cargo test && cargo clippy --all-targets -- -D warnings && cargo build --release
cd ../.. && node Tester/test_ferox_parity.mjs
```
