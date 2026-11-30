# Arsitektur Clean + Domain-Driven Design (DDD) — `agentcli`

Dokumen ini mendefinisikan batas lapisan, Bounded Context, Aggregate, kontrak Port/Adapter, serta aturan dependensi untuk `Proyek/agentcli`.

## 1. Gambaran Besar & Dependency Rule

`agentcli` disusun dalam **4 lapisan konsentris** (Clean Architecture + DDD) dengan arah dependensi ketat menuju dalam (**Dependency Inversion**):

```mermaid
flowchart TB
  subgraph L4["Layer 4: Interfaces (Delivery & Composition Root)"]
    CLI["cli/entry.js · tui-entry.js · args.js"]
    CR["cli/container.js (Composition Root)"]
    REPL["repl/run-repl.js"]
    TUI["tui/App.jsx · components.jsx"]
    HDL["headless/run-headless.js"]
  end

  subgraph L2["Layer 2: Application (Use Cases — 0 Node I/O, 0 UI)"]
    SES["agent-session.js (Aggregate Root)"]
    TURN["run-turn.js (Unified Agent Loop)"]
    CMD["slash-commands.js (Unified Commands)"]
    CMP["compact-history.js"]
    PRM["build-system-prompt.js"]
    REG["tool-registry.js"]
  end

  subgraph L3["Layer 3: Infrastructure (Adapters & I/O)"]
    CFG["config/paths.js · providers.js"]
    LLM["llm/openai-client.js"]
    PER["persistence/file-session-repo · file-checkpoint-repo"]
    SKR["skills/file-skill-repo · project-context"]
    TLS["tools/fs-tools · web-client · os-sandbox"]
    MCP["mcp/stdio-mcp-manager.js"]
  end

  subgraph L1["Layer 1: Domain (Pure JS — 0 Node I/O, 0 Network, 0 UI)"]
    DCON["conversation/message · session · usage"]
    DPOL["policy/diff · glob · html · security"]
    DSKL["skill/skill.js"]
    DPRT["ports.js (Port Contracts)"]
  end

  CLI --> REPL & TUI & HDL
  REPL & TUI & HDL --> CR
  REPL & TUI & HDL --> TURN & CMD
  CR --> SES & REG
  CR --> CFG & LLM & PER & SKR & TLS & MCP
  SES & TURN & CMD & CMP & PRM & REG --> DCON & DPOL & DSKL & DPRT
  LLM & PER & SKR & TLS & MCP --> DCON & DPOL & DSKL
```

### Aturan Dependensi (Ditegakkan Otomatis)
Aturan berikut diaudit secara statis oleh [test_agentcli_architecture.mjs](file:///Applications/MAMP/htdocs/IDE/Tester/test_agentcli_architecture.mjs):

| Lapisan | Boleh Mengimpor | Dilarang Mengimpor |
|---|---|---|
| `src/domain/**` | Hanya `domain/**` | `node:*`, `react`, `ink`, `application/`, `infrastructure/`, `interfaces/` |
| `src/application/**` | Hanya `domain/**`, `application/**` | `node:*`, `react`, `ink`, `infrastructure/`, `interfaces/` |
| `src/infrastructure/**` | `domain/**`, `infrastructure/**`, Node stdlib | `react`, `ink`, `application/`, `interfaces/` |
| `src/interfaces/**` | Semua lapisan (Composition Root + Delivery) | — |

---

## 2. Peta Bounded Context & Struktur Direktori

```
Proyek/agentcli/
├── bin/
│   ├── agentcli.js                           # Shell 1-baris -> interfaces/cli/entry.js
│   └── agentcli-tui.js                       # Shell 1-baris -> interfaces/cli/tui-entry.js
└── src/
    ├── domain/                               # Inti bisnis murni (deterministik, instan diuji)
    │   ├── ports.js                          # Kontrak Port (LLMPort, SessionRepositoryPort, dll.)
    │   ├── conversation/
    │   │   ├── message.js                    # rollbackFailedTurn, messagesToBlocks, summarizeToolArgs
    │   │   ├── session.js                    # createSessionId, validateSessionId, summarizeSession, formatSessions
    │   │   └── usage.js                      # UsageTracker, MODEL_RATES, estimateMessagesTokens, estimateCost
    │   ├── policy/
    │   │   ├── diff.js                       # LCS line diff (diffText)
    │   │   ├── glob.js                       # globToRegex
    │   │   ├── html.js                       # decodeHtmlEntities, htmlToText, parseDuckDuckGoHtml
    │   │   └── security.js                   # RISKY_COMMAND_RE, checkSandboxPolicy, sanitizedEnv, validateUrl/SSRF
    │   └── skill/
    │       └── skill.js                      # parseFrontmatter, formatSkillCatalog
    │
    ├── application/                          # Orkestrasi Use Case (100% Dependency Injection)
    │   ├── agent-session.js                  # Aggregate Root: menjaga seluruh invarian sesi aktif
    │   ├── run-turn.js                       # Use Case tunggal agent loop (REPL + TUI + Headless)
    │   ├── slash-commands.js                 # Dispatcher tunggal slash command (REPL + TUI)
    │   ├── compact-history.js                # Use Case pemadatan konteks (/compact)
    │   ├── build-system-prompt.js            # Use Case perakitan system prompt
    │   └── tool-registry.js                  # TOOL_DEFS (10 tool) + factory createToolExecutor(adapters)
    │
    ├── infrastructure/                       # Implementasi teknis I/O, OS, HTTP, & Child Process
    │   ├── config/
    │   │   ├── paths.js                      # configHome, configDir, sessionsDir, checkpointsDir, packageRoot
    │   │   └── providers.js                  # PROVIDERS registry + resolveProvider
    │   ├── llm/
    │   │   └── openai-client.js              # LLMClient (JSON + SSE), fetchModels, switchModel
    │   ├── persistence/
    │   │   ├── file-session-repo.js          # JSON files di ~/.config/agentcli/sessions/
    │   │   └── file-checkpoint-repo.js       # Snapshot file di ~/.config/agentcli/checkpoints/
    │   ├── skills/
    │   │   ├── file-skill-repo.js            # Pemindaian SKILL.md (proyek > global > bawaan)
    │   │   └── project-context.js            # Pembacaan AGENTS.md / CLAUDE.md / GEMINI.md
    │   ├── tools/
    │   │   ├── fs-tools.js                   # read_file, write_file, edit_file, list_dir, glob, grep
    │   │   ├── web-client.js                 # webFetch & webSearch (anti-SSRF termasuk redirect)
    │   │   └── os-sandbox.js                 # macOS Seatbelt / Linux bwrap / policy-only + execDirect
    │   └── mcp/
    │       └── stdio-mcp-manager.js          # Klien MCP JSON-RPC 2.0 stdio + McpManager
    │
    └── interfaces/                           # Lapisan pengiriman (tipis) & Composition Root
        ├── cli/
        │   ├── args.js                       # Parser flag CLI tunggal (--provider, --resume, --sandbox, ...)
        │   ├── container.js                  # Composition Root: wiring infrastructure -> application
        │   ├── entry.js                      # Router utama (headless / TUI / REPL)
        │   └── tui-entry.js                  # Router khusus agentcli-tui
        ├── headless/
        │   └── run-headless.js               # Adapter stdout/stderr untuk `-p`
        ├── repl/
        │   └── run-repl.js                   # Adapter readline teks murni
        └── tui/
            ├── App.jsx                       # Controller Ink tipis
            ├── components.jsx                # Komponen UI presentasional murni
            └── tui.mjs                       # Bundle esbuild (`npm run build`)
```

---

## 3. Aggregate Root & Invarian Utama (`AgentSession`)

`AgentSession` ([agent-session.js](file:///Applications/MAMP/htdocs/IDE/Proyek/agentcli/src/application/agent-session.js)) bertindak sebagai **Aggregate Root** sesi aktif yang menyatukan:

1. **Konsistensi Reset (`/clear`)**: `session.reset()` selalu sekaligus me-rebuild system prompt, membuat `sessionId` baru (agar sesi lama di disk tidak tertimpa), mereset `CheckpointStore` ke ID baru, dan mereset `UsageTracker`.
2. **Konsistensi Resume (`/resume`, `--resume`)**: `session.resume(ref)` selalu memastikan pesan `role: "system"` tetap berada di indeks `0` dan menyinkronkan `CheckpointStore` ke ID sesi yang dimuat.
3. **Konsistensi Protokol pada Error**: `runTurn()` ([run-turn.js](file:///Applications/MAMP/htdocs/IDE/Proyek/agentcli/src/application/run-turn.js)) memanggil `rollbackFailedTurn()` saat terjadi kegagalan API agar tidak pernah ada `assistant(tool_calls)` menggantung tanpa balasan `role: "tool"`.
4. **Satu Jalur Eksekusi**: REPL, TUI, dan Headless seluruhnya mengeksekusi giliran lewat `runTurn()` dan berkomunikasi melalui `TurnObserver` (`onDelta`, `onUsage`, `onAssistantMessage`, `onToolStart`, `onToolResult`).

---

## 4. Pemetaan Ports & Adapters

| Port (`domain/ports.js`) | Adapter Produksi (`infrastructure/`) | Uji Isolasi (`Tester/`) |
|---|---|---|
| `LLMPort` | `llm/openai-client.js` (`LLMClient`) | In-memory stub / local HTTP server |
| `SessionRepositoryPort` | `persistence/file-session-repo.js` | In-memory `Map` / `AGENTCLI_HOME` tmpdir |
| `CheckpointStorePort` | `persistence/file-checkpoint-repo.js` | No-op mock / `AGENTCLI_HOME` tmpdir |
| `McpGatewayPort` | `mcp/stdio-mcp-manager.js` (`McpManager`) | Fake MCP stdio server Node |
| Tool Executor | `interfaces/cli/container.js` → `application/tool-registry.js` | Stub async `executeTool` |

---

## 5. Panduan Menambah Fitur Baru

- **Menambah kebijakan/aturan murni** (mis. tarif model baru, pola perintah berisiko, parser): tambahkan di `src/domain/` — tidak perlu mock OS/network saat menguji.
- **Menambah slash command baru**: tambahkan sekali di `src/application/slash-commands.js` → otomatis tersedia di REPL dan TUI.
- **Menambah tool bawaan baru**:
  1. Implementasikan adapter I/O di `src/infrastructure/tools/`.
  2. Daftarkan skema & case di `src/application/tool-registry.js`.
  3. Sambungkan di Composition Root `src/interfaces/cli/container.js`.
- **Menambah antarmuka baru** (mis. HTTP daemon / Web UI / Telegram bot): buat folder baru di `src/interfaces/<nama>/` yang memanggil `createAgentSession()`, `dispatchSlashCommand()`, dan `runTurn()` tanpa menyentuh `domain/`, `application/`, maupun `infrastructure/`.
- **Validasi wajib setelah perubahan**: jalankan `npm run build` di `Proyek/agentcli` dan `node Tester/test_agentcli_architecture.mjs`.
