# ferox (Fe₂O₃)

**Universal agentic CLI in Rust** — single native executable (~5.5 MB, zero runtime dependencies) supporting any OpenAI-compatible LLM provider (OpenAI, Anthropic, Gemini, OpenRouter, Groq, DeepSeek, Ollama, LM Studio, or any custom endpoint).

> **Why `ferox`?** *Fe* (Iron) + *Ox* (Oxide) = **Fe₂O₃** — the iron oxide behind Planet Mars and **Rust**, paired with Latin *ferox* (fast & relentless).

---

## Install (Semua Laptop — Tanpa Perlu Rust / Node / Python)

### macOS (Apple Silicon M1–M4 & Intel) & Linux (x64 & ARM64)
```bash
curl -fsSL https://raw.githubusercontent.com/FAJRIAG/ferox/main/install.sh | sh
```

### Windows (PowerShell)
```powershell
irm https://raw.githubusercontent.com/FAJRIAG/ferox/main/install.ps1 | iex
```

### Dari Source via Cargo (OS / Arsitektur apa pun)
```bash
cargo install --git https://github.com/FAJRIAG/ferox ferox
```

---

## Quickstart

Jalankan `ferox` di folder proyek mana pun — saat pertama kali dijalankan, **Interactive Setup Wizard** otomatis muncul untuk memilih provider, endpoint, API key (tersimpan aman di `~/.config/ferox/config.json`, `chmod 600`), dan daftar model lengkap yang bisa dicari & di-scroll:

```bash
ferox                         # TUI interaktif (otomatis Setup Awal jika belum dikonfigurasi)
ferox --setup                 # Ubah provider / endpoint / API key / model kapan saja
ferox --reset                 # Hapus semua config, sesi, checkpoint, dan setup ulang dari nol
ferox --repl                  # Mode REPL teks polos
ferox -p "ringkas repo ini"   # Mode headless satu kali jalan
ferox --resume                # Lanjutkan sesi terakhir
ferox --sandbox               # Aktifkan OS sandbox untuk run_bash (macOS Seatbelt / Linux bwrap)
```

---

## Fitur Utama

- **Zero Hardcode & Universal Provider**: mendukung `openai`, `anthropic`, `gemini`, `openrouter`, `groq`, `deepseek`, `ollama`, `lmstudio`, dan endpoint OpenAI-compatible kustom — mengambil seluruh daftar `/models` tanpa batas dengan kotak pencarian multi-kata & scroll cepat.
- **20 Built-in Expert Engineering Skills** tertanam langsung di binary (dimuat *on-demand* agar hemat token): `ai-agent-engineering`, `api-design`, `architecture-ddd`, `ci-cd-devops`, `code-review`, `codebase-scout`, `concurrency-async`, `database-sql`, `debugging`, `documentation`, `frontend-ui`, `git-workflow`, `long-jobs`, `migration-upgrade`, `observability-sre`, `performance`, `planning-spec`, `refactor-clean`, `security-audit`, `tdd-testing`.
- **Integrasi Native [`skills.sh`](https://www.skills.sh/)** (100% Rust, tanpa Node/`npx`):
  - Auto-discover `.agents/skills/` & `~/.agents/skills/` (prioritas lokal meng-override built-in).
  - `/skills` (picker interaktif + search), `/skills find <kata>` (cari live & `Enter` langsung install di TUI), `/skills add <owner/repo[/skill]> [-g]`, `/skills remove <nama> [-g]`.
- **TUI Modern (`ratatui`)**: streaming markdown + syntax highlighting, live Activity Panel, `@file` autocomplete patuh `.gitignore`, `/` slash command popup, multi-line input (`Shift+Enter` + bracketed paste), riwayat prompt (`↑`/`↓`), context-window gauge + auto-compact (`>= 80%`), `Esc` interrupt instan + process-group cleanup, checkpoint & `/undo`, MCP stdio (`/mcp`), auto-retry HTTP `429`/`5xx`.

---

## Slash Commands Utama

| Perintah | Fungsi |
|---|---|
| `/model [id]` | Ganti model aktif lewat picker interaktif (kotak pencarian + scroll) |
| `/skills [find\|add\|rm]` | Lihat 20 built-in + skill lokal, atau cari & install dari `skills.sh` |
| `/resume [id]` / `/sessions` | Lanjutkan atau lihat riwayat sesi tersimpan |
| `/undo [n]` / `/checkpoints` | Kembalikan file & percakapan ke snapshot sebelum edit |
| `/diff` / `/copy` | Lihat diff perubahan atau salin jawaban terakhir ke clipboard OS |
| `/compact` / `/stats` | Padatkan konteks percakapan / lihat penggunaan token & estimasi biaya |
| `/sandbox [on\|off]` | Toggle OS sandbox & pembersihan secret env untuk `run_bash` |
| `/mcp [reload]` | Lihat atau muat ulang server MCP stdio (`.ferox/mcp.json`) |
| `/config` / `/reset` | Cek konfigurasi aktif / hapus total & jalankan ulang Setup Awal |

---

## Arsitektur & Pengembangan Lokal

Mengikuti **Clean Architecture + DDD 4 lapisan** (`domain` → `application` → `infrastructure` → `interfaces`) di [`Proyek/ferox/`](Proyek/ferox/).

```bash
cd Proyek/ferox
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
cargo build --release
cd ../.. && node Tester/test_ferox_parity.mjs
```
