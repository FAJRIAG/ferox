# ferox (Fe₂O₃)

**Universal Agentic Coding CLI dalam Rust** — satu binary native (~5,5 MB, tanpa dependensi Node.js/Python) yang bisa dipakai dengan **provider LLM OpenAI-compatible mana pun** (OpenAI, Anthropic, Gemini, OpenRouter, Groq, DeepSeek, Ollama, LM Studio, atau gateway/router kustom).

> **Filosofi nama `ferox`**: **Fe** (Ferrum/Besi, unsur no. 26) + **Ox** (Oksida) = **Fe₂O₃** — senyawa kimia penyebab warna merah **Planet Mars** sekaligus arti harfiah **Rust**, dipadukan dengan kata Latin *ferox* (*cepat, tajam, tak terhentikan*).

---

## Daftar Isi

1. [Dukungan OS & Arsitektur](#dukungan-os--arsitektur)
2. [Instalasi (Semua Laptop)](#instalasi-semua-laptop)
3. [Quickstart & Setup Awal](#quickstart--setup-awal)
4. [Daftar Provider LLM Bawaan](#daftar-provider-llm-bawaan)
5. [Mode Eksekusi & Referensi Flag CLI](#mode-eksekusi--referensi-flag-cli)
6. [Antarmuka TUI & Keyboard Shortcuts](#antarmuka-tui--keyboard-shortcuts)
7. [Referensi Lengkap Slash Commands](#referensi-lengkap-slash-commands)
8. [20 Built-in Expert Skills & Integrasi `skills.sh`](#20-built-in-expert-skills--integrasi-skillssh)
9. [11 Built-in Agent Tools, Subagents & MCP Server](#11-built-in-agent-tools-subagents--mcp-server)
10. [Keamanan, Sandbox OS & Izin Granular](#keamanan-sandbox-os--izin-granular)
11. [Konfigurasi, File Lokal & Environment Variables](#konfigurasi-file-lokal--environment-variables)
12. [Arsitektur & Pengembangan Lokal](#arsitektur--pengembangan-lokal)
13. [Troubleshooting](#troubleshooting)

---

## Dukungan OS & Arsitektur

Binary release prebuilt tersedia otomatis di [GitHub Releases](https://github.com/FAJRIAG/ferox/releases) dengan verifikasi `SHA256SUMS.txt`:

| OS / Perangkat | Target Arsitektur | Arsip Release | OS Sandbox `run_bash` | Clipboard `/copy` |
|---|---|---|---|---|
| **macOS Apple Silicon** (M1–M4) | `aarch64-apple-darwin` | `ferox-aarch64-apple-darwin.tar.gz` | macOS Seatbelt (`sandbox-exec`) | `pbcopy` |
| **macOS Intel** | `x86_64-apple-darwin` | `ferox-x86_64-apple-darwin.tar.gz` | macOS Seatbelt (`sandbox-exec`) | `pbcopy` |
| **Linux x64 / WSL2** | `x86_64-unknown-linux-gnu` | `ferox-x86_64-unknown-linux-gnu.tar.gz` | Bubblewrap (`bwrap`) / Policy | `wl-copy` / `xclip` / `xsel` |
| **Linux ARM64** | `aarch64-unknown-linux-gnu` | `ferox-aarch64-unknown-linux-gnu.tar.gz` | Bubblewrap (`bwrap`) / Policy | `wl-copy` / `xclip` / `xsel` |
| **Windows 10/11 x64** | `x86_64-pc-windows-msvc` | `ferox-x86_64-pc-windows-msvc.zip` | Policy + Secret Scrub + Tree-kill | `clip` |

---

## Instalasi (Semua Laptop)

Tidak perlu menginstall Rust, Node.js, atau Python untuk memakai binary release.

### 1. macOS (M1–M4 & Intel) dan Linux (x64 & ARM64)
```bash
curl -fsSL https://raw.githubusercontent.com/FAJRIAG/ferox/master/install.sh | sh
```

Opsi kustomisasi installer:
```bash
# Pasang versi tertentu atau ke direktori tertentu
FEROX_VERSION=v0.2.1 FEROX_INSTALL_DIR="$HOME/.local/bin" \
  curl -fsSL https://raw.githubusercontent.com/FAJRIAG/ferox/master/install.sh | sh
```
- Script otomatis mendeteksi OS & CPU, mengunduh binary yang tepat, memverifikasi **SHA256**, memasang `ferox` beserta symlink `ferox-tui` ke `/opt/homebrew/bin` (macOS Homebrew), `/usr/local/bin`, atau `~/.local/bin` tanpa memaksa `sudo`.

### 2. Windows 10 / 11 (PowerShell)
```powershell
irm https://raw.githubusercontent.com/FAJRIAG/ferox/master/install.ps1 | iex
```
- Script otomatis mengunduh `ferox-x86_64-pc-windows-msvc.zip`, memverifikasi **SHA256**, mengekstrak `ferox.exe` ke `%LOCALAPPDATA%\ferox\bin`, dan menambahkannya ke **User PATH** secara otomatis. Buka ulang terminal lalu ketik `ferox`.

### 3. Build dari Source via Cargo (Semua OS / Arsitektur)
Jika sudah memiliki Rust toolchain (`rustc` / `cargo`):
```bash
cargo install --git https://github.com/FAJRIAG/ferox ferox
```

### 4. Instalasi Jika Repo Masih Private (via GitHub CLI `gh`)
Jika repositori berstatus **Private** dan belum dibuka ke publik:
```bash
gh auth login
gh release download v0.2.1 -R FAJRIAG/ferox -p "*$(uname -m)*"
```

### Update & Uninstall
- **Notifikasi Update Otomatis**: setiap kali pengguna membuka `ferox`, rilis terbaru GitHub dicek otomatis di background (non-blocking 0ms, di-cache 2 jam) dan menampilkan badge `[⬆ vX.Y.Z · /update]` di TUI/REPL bila ada versi baru.
- **Update ke versi terbaru (1 perintah)**: ketik `/update` di dalam TUI/REPL atau jalankan di terminal:
  ```bash
  ferox --update
  ```
  (`ferox` otomatis mengunduh binary yang sesuai dengan OS/CPU, memverifikasi **SHA256**, dan mengganti binary lama secara atomik).
- **Uninstall bersih**:
  - macOS / Linux:
    ```bash
    rm -f "$(command -v ferox)" "$(command -v ferox-tui)"
    rm -rf ~/.config/ferox   # opsional: hapus config, sesi, dan riwayat
    ```
  - Windows (PowerShell):
    ```powershell
    Remove-Item -Recurse -Force "$env:LOCALAPPDATA\ferox"
    Remove-Item -Recurse -Force "$HOME\.config\ferox"  # opsional
    ```

---

## Quickstart & Setup Awal

### 1. Jalankan Setup Interaktif Pertama Kali
Masuk ke folder proyek mana saja lalu jalankan:
```bash
ferox
```

Saat pertama kali dijalankan (ketika `~/.config/ferox/config.json` belum ada), **First-Run Setup Wizard** otomatis muncul:
1. **Pilih Provider LLM** — pilih angka `1–9` (`openai`, `anthropic`, `gemini`, `openrouter`, `groq`, `deepseek`, `ollama`, `lmstudio`, atau `custom`).
2. **Base URL** — otomatis terisi untuk preset, atau masukkan URL OpenAI-compatible kustom (mis. `https://api.example.com/v1`) untuk `custom`.
3. **API Key** — ketik/paste API key (input tersamarkan sebagai `****`, disimpan ke `~/.config/ferox/config.json` dengan izin `0600`), atau tekan `Enter` untuk memakai environment variable (Ollama/LM Studio tidak butuh API key).
4. **Pilih Model Interaktif** — `ferox` otomatis menarik **seluruh daftar model** dari `<base_url>/models` tanpa batasan jumlah. Langsung ketik kata kunci multi-kata di kotak pencarian (mis. `claude sonnet` atau `deepseek free`), scroll dengan `↑`/`↓`/`PgUp`/`PgDn`/mouse wheel, lalu tekan `Enter`.

### 2. Contoh Pemakaian Harian
```bash
# Buka TUI interaktif di proyek saat ini
ferox

# Jalankan tugas sekali jalan (headless / skrip / CI)
ferox -p "audit keamanan endpoint login dan buat ringkasan per file"

# Headless dengan auto-approve perintah berisiko + sandbox OS aktif
ferox --sandbox --yes -p "jalankan semua unit test dan perbaiki jika ada yang gagal"

# Pakai model lokal Ollama tanpa API key
ferox --provider ollama --model qwen2.5-coder:7b

# Pakai endpoint kustom sementara tanpa mengubah config tersimpan
ferox --provider custom --base-url https://api.example.com/v1 --api-key sk-... --model nama-model

# Lanjutkan sesi percakapan terakhir (atau sesi tertentu)
ferox -r
ferox --resume 20261130-204500-a1b2

# Ubah provider / API key / model kapan saja
ferox --setup

# Hapus total semua config, sesi, checkpoint, dan setup ulang dari nol
ferox --reset
```

---

## Daftar Provider LLM Bawaan

`ferox` tidak menanam (hardcode) endpoint pribadi atau kredensial apa pun. Semua preset berikut tersedia langsung lewat `--provider` atau Setup Wizard:

| Provider | Base URL Default | Env Var API Key | Model Default |
|---|---|---|---|
| `openai` | `https://api.openai.com/v1` | `OPENAI_API_KEY` | `gpt-4o-mini` |
| `anthropic` | `https://api.anthropic.com/v1` | `ANTHROPIC_API_KEY` | `claude-sonnet-4-5` |
| `gemini` | `https://generativelanguage.googleapis.com/v1beta/openai` | `GEMINI_API_KEY` | `gemini-2.5-flash` |
| `openrouter` | `https://openrouter.ai/api/v1` | `OPENROUTER_API_KEY` | `openai/gpt-4o-mini` |
| `groq` | `https://api.groq.com/openai/v1` | `GROQ_API_KEY` | `llama-3.3-70b-versatile` |
| `deepseek` | `https://api.deepseek.com/v1` | `DEEPSEEK_API_KEY` | `deepseek-chat` |
| `ollama` | `http://localhost:11434/v1` | *(tidak perlu)* | `qwen2.5-coder:7b` |
| `lmstudio` | `http://localhost:1234/v1` | *(tidak perlu)* | `local-model` |
| `custom` | Wajib isi via `--base-url` / Setup | `OPENAI_API_KEY` atau `--api-key` | `gpt-4o-mini` |

---

## Mode Eksekusi & Referensi Flag CLI

`ferox` menyediakan 3 antarmuka yang seluruhnya memakai satu mesin eksekusi inti (`run_turn` + `dispatch_slash_command`):
- **TUI Interaktif (default pada TTY)**: dashboard `ratatui` penuh dengan streaming markdown, syntax highlighting, popup `/` & `@file`, picker interaktif, dan panel aktivitas live.
- **REPL Teks Polos (`--repl` atau otomatis jika stdin/stdout berupa pipe)**: cocok untuk terminal minimal, SSH lambat, atau otomatisasi pipe.
- **Headless (`-p "..."`)**: menjalankan satu prompt sampai selesai, mencetak jawaban ke `stdout` (log tool ke `stderr`), lalu keluar dengan exit code yang jelas.

| Flag | Alias / Env | Deskripsi |
|---|---|---|
| `--provider <nama>` | `FEROX_PROVIDER` | Pilih preset provider (`openai`, `anthropic`, `gemini`, `openrouter`, `groq`, `deepseek`, `ollama`, `lmstudio`, `custom`) |
| `--model <id>` | — | Override model ID aktif untuk sesi ini |
| `--base-url <url>` | — | Override URL endpoint OpenAI-compatible |
| `--api-key <key>` | — | Override API key secara eksplisit |
| `-p, --prompt <teks>` | — | Mode headless sekali jalan |
| `-y, --yes` | — | Auto-approve perintah berisiko pada mode headless |
| `--no-stream` | — | Matikan SSE streaming (gunakan respons non-streaming untuk provider tertentu) |
| `--repl` | — | Paksa mode REPL teks polos meskipun berjalan di TTY |
| `-r, --resume [no\|id]` | — | Lanjutkan sesi terakhir (`-r`), nomor urutan (`-r 2`), atau ID sesi spesifik |
| `--sandbox` | `FEROX_SANDBOX=1` | Aktifkan OS sandbox & penyaringan env rahasia untuk `run_bash` |
| `--setup` | — | Jalankan Interactive Setup Wizard |
| `--update` | — | Cek rilis terbaru di GitHub & perbarui binary `ferox` secara otomatis |
| `--reset` | — | Hapus total config, sesi, checkpoint, dan riwayat prompt (di TTY lanjut Setup Awal) |
| `-h, --help` | — | Tampilkan bantuan CLI |
| `-V, --version` | — | Tampilkan versi `ferox` |

---

## Antarmuka TUI & Keyboard Shortcuts

### Fitur TUI
- **Top Status Bar persisten**: menampilkan versi `ferox`, host endpoint, model aktif, mode `[AUTO]` / `[CONFIRM]`, status `[SANDBOX]`, jumlah tool & skill, serta **context-window pressure gauge** (hijau → kuning `>= 60%` → merah `>= 80%`, auto-compact otomatis saat mendekati batas).
- **Live Activity Panel**: spinner animasi, fase berjalan, nomor ronde tool, timer elapsed, cuplikan reasoning/thinking, dan live output `run_bash`.
- **Markdown + Syntax Highlighting + Diff berwarna**: blok kode diberi highlight bahasa, `edit_file`/`write_file` menampilkan kartu diff berwarna merah/hijau.
- **Exit Summary otomatis**: saat keluar (`/q` atau `Ctrl+C`), `ferox` mencetak ID sesi dan perintah siap copy-paste (`ferox --resume <id>`).

### Keyboard Shortcuts

| Tombol | Fungsi |
|---|---|
| `/` | Buka popup autocomplete slash command (`↑`/`↓` pilih, `Tab` lengkapi, `Enter` jalankan) |
| `@<nama>` | Buka popup autocomplete file workspace patuh `.gitignore` (`Tab`/`Enter` sisipkan path) |
| `Shift+Enter` | Sisipkan baris baru pada input multi-baris (paste panjang otomatis ter-wrap penuh tanpa submit prematur) |
| `Ctrl+V` / `Alt+V` | Tempel teks langsung dari clipboard OS (`pbpaste`/`wl-paste`/`xclip`/PowerShell) |
| `Drag / Double-Klik Mouse` | Blok atau pilih kata di riwayat chat lalu **salin otomatis** ke clipboard OS |
| `Alt+M` | Toggle cepat antara scroll/drag TUI vs mode seleksi teks terminal native (`[SELECT]`) |
| `Ctrl+O` | Buka **Overlay Pantauan Subagent Live** (tab subagent + scroll log + tekan `X` untuk menghentikan background subagent) |
| `Enter` | Kirim prompt — **tetap bisa mengirim prompt saat agen/subagent berjalan** (masuk antrean & langsung disisipkan di giliran berikutnya) |
| `Alt+X` | Kosongkan antrean prompt susulan |
| `↑` / `↓` | Navigasi riwayat prompt persisten (`~/.config/ferox/history.txt`) atau item di dalam popup/picker |
| `Shift+Tab` | Toggle mode `AUTO` (eksekusi langsung) ↔ `CONFIRM` (minta konfirmasi sebelum edit/bash) |
| `PgUp` / `PgDn` / Mouse Wheel | Scroll riwayat percakapan atau daftar panjang pada modal picker |
| `Home` / `End` | Lompat ke item paling awal / akhir di dalam modal picker |
| `Esc` | **Hentikan turn, subprocess, atau background subagent yang sedang berjalan** (memutus stream + membersihkan process group + rollback state parsial), atau tutup popup/picker |
| `Ctrl+C` / `Ctrl+D` | Keluar dari `ferox` dengan ringkasan sesi tersimpan |

---

## Referensi Lengkap Slash Commands

| Kategori | Perintah | Fungsi |
|---|---|---|
| **Model** | `/model [filter\|id]` | Buka picker interaktif seluruh model dengan kotak pencarian multi-kata, atau langsung ganti ke model ID tertentu |
| **Skills** | `/skills` | Buka picker interaktif seluruh skill (20 built-in + lokal + `skills.sh`) dengan kotak pencarian |
| **Skills** | `/skills <nama>` | Tampilkan isi lengkap playbook suatu skill |
| **Skills** | `/skills find <kata>` | Cari skill live dari direktori `https://www.skills.sh/` (di TUI tekan `Enter` untuk install langsung) |
| **Skills** | `/skills add <owner/repo[/skill]> [-g]` | Install skill dari `skills.sh` / GitHub ke `.agents/skills/` (atau `-g` ke `~/.agents/skills/`), langsung aktif tanpa restart |
| **Skills** | `/skills remove <nama> [-g]` | Hapus skill lokal atau global (`-g`) (skill built-in tidak dapat dihapus) |
| **Tools** | `/mcp [reload]` | Cek status server MCP stdio & daftar tool eksternal, atau muat ulang konfigurasi MCP |
| **Tools** | `/sandbox [on\|off]` | Cek status backend sandbox OS atau aktifkan/matikan (disimpan ke `config.json`) |
| **Sesi** | `/sessions` | Tampilkan daftar sesi percakapan tersimpan untuk proyek saat ini |
| **Sesi** | `/resume [no\|id]` | Buka picker sesi interaktif atau langsung muat ulang sesi berdasarkan nomor/ID |
| **Sesi** | `/checkpoints` | Tampilkan daftar snapshot checkpoint file sebelum setiap perubahan `write_file`/`edit_file` |
| **Sesi** | `/undo [no]` | Buka picker undo interaktif atau pulihkan file & riwayat percakapan ke sebelum checkpoint tertentu |
| **Konteks** | `/stats` atau `/cost` | Tampilkan rincian token input/output, tekanan context window, dan estimasi biaya sesi |
| **Konteks** | `/compact [fokus]` | Padatkan riwayat percakapan lama menjadi ringkasan padat (opsional: arahkan fokus ringkasan) |
| **Git** | `/diff [staged]` | Tampilkan `git status` dan diff perubahan workspace (`staged` untuk perubahan yang sudah di-stage) |
| **Umum** | `/cd [path]` | Lihat direktori workspace aktif atau pindah ke folder proyek lain tanpa restart |
| **Umum** | `/copy` | Salin jawaban asisten terakhir langsung ke clipboard OS |
| **Umum** | `/mouse` | Toggle mode seleksi teks terminal native vs scroll & drag TUI (`Alt+M`) |
| **Umum** | `/subagents [stop]` | Buka modal pantauan live (`Ctrl+O`) atau hentikan background subagent (`/subagents stop`) |
| **Umum** | `/config` | Tampilkan konfigurasi aktif, lokasi file, preferensi, dan aturan izin (`allow`/`deny`) |
| **Umum** | `/clear` | Mulai sesi percakapan baru & muat ulang system prompt (membaca ulang `AGENTS.md` & skill terbaru) |
| **Umum** | `/update [check]` | Cek ketersediaan versi baru atau langsung perbarui binary `ferox` otomatis |
| **Umum** | `/reset` | Hapus total config, sesi, checkpoint, dan riwayat prompt |
| **Umum** | `/help` | Tampilkan ringkasan seluruh perintah dan shortcut |
| **Umum** | `/quit`, `/exit`, `/q` | Keluar dari `ferox` dan tampilkan perintah `ferox --resume <id>` |

---

## 20 Built-in Expert Skills & Integrasi `skills.sh`

### Cara Kerja Hemat Token (On-Demand)
System prompt `ferox` hanya memuat **katalog 1 baris** (`nama: deskripsi`) untuk setiap skill yang tersedia. Saat tugas pengguna cocok dengan suatu skill, agent otomatis memanggil tool `skill` terlebih dahulu untuk memuat playbook lengkapnya (*progressive disclosure*) — jadi 20 skill mendalam tidak membebani kuota token di setiap percakapan biasa.

### Daftar 20 Built-in Expert Skills (Tertanam di Binary)
Seluruh skill berikut selalu tersedia di folder kosong maupun proyek mana saja tanpa setup tambahan:

| Kelompok | Nama Skill | Cakupan Playbook |
|---|---|---|
| **Architecture & Design** | `architecture-ddd` | Clean Architecture, Hexagonal Ports & Adapters, batas layer DDD, value objects |
| | `planning-spec` | Spesifikasi teknis, non-goals, vertical slices, edge cases & verification gates |
| | `codebase-scout` | Pemetaan repositori cepat, pelacakan call/data flow, ringkasan konteks padat |
| | `api-design` | Kontrak REST/GraphQL/RPC, idempotency, cursor pagination, error RFC 9457, versioning |
| | `database-sql` | Pemodelan skema, migrasi zero-downtime (Expand-Migrate-Contract), composite index, `EXPLAIN ANALYZE`, deadlock |
| | `frontend-ui` | Sistem desain terukur, anti AI-slop, WCAG 2.2 AA, state lengkap (`loading`/`empty`/`error`), Core Web Vitals |
| | `ai-agent-engineering` | Skema tool, SSE streaming, manajemen konteks/compaction, RAG grounding, pertahanan prompt-injection, eval |
| **Quality, Debug & Security** | `debugging` | Debugging ilmiah berbasis hipotesis terukur, isolasi `git bisect`, fix akar masalah + regression test |
| | `code-review` | Review diff multi-aksis berbasis bukti (`file:line`) dengan klasifikasi risiko P0–P3 |
| | `tdd-testing` | Red-Green-Refactor, piramida test deterministik, boundary matrix, eliminasi test flaky |
| | `refactor-clean` | Refactoring aman tanpa mengubah perilaku, characterization tests, YAGNI & penghapusan over-engineering |
| | `concurrency-async` | Anti deadlock, lock-across-await, cancellation safety, backpressure, retry jitter & idempotency |
| | `performance` | Optimasi measure-first, profiling CPU/RAM/I/O/DB, perbaikan algoritmik, benchmark before/after |
| | `security-audit` | Audit CWE source-to-sink: SQLi/CMDi, path traversal, SSRF, authN/authZ/IDOR, XSS/CSRF, secrets |
| **Delivery, Ops & Docs** | `git-workflow` | Atomic commits, Conventional Commits, resolusi konflik aman, `git bisect`, SemVer & release |
| | `ci-cd-devops` | Pipeline CI fail-fast, Docker multi-stage non-root, pinning supply-chain, rollout & rollback |
| | `observability-sre` | Structured logging bebas secret, RED/USE metrics, OpenTelemetry tracing, triage insiden & postmortem |
| | `migration-upgrade` | Upgrade framework/runtime/dependensi bertahap, Strangler Fig, parity harness, sunset aman |
| | `long-jobs` | Eksekusi build/test/server panjang secara aman, `pipefail`, readiness check, nol proses orphan |
| | `documentation` | README yang terverifikasi ke kode nyata, ADR, API docs, dan operational runbooks |

### Urutan Prioritas Override Skill (Atas Menang)
Jika Anda ingin menimpa skill bawaan atau menambah skill khusus proyek:
1. `<cwd>/skills/<nama>/SKILL.md` *(proyek)*
2. `<cwd>/.agents/skills/<nama>/SKILL.md` *(standar proyek `skills.sh`)*
3. `<cwd>/.ferox/skills/<nama>/SKILL.md` *(proyek tersembunyi)*
4. `~/.agents/skills/<nama>/SKILL.md` *(standar global `skills.sh`)*
5. `~/.config/ferox/skills/<nama>/SKILL.md` *(global `ferox`)*
6. **20 Built-in Expert Skills** *(tertanam di binary)*

### Integrasi Native [`skills.sh`](https://www.skills.sh/) (Tanpa Node/`npx`)
```bash
# Cari skill komunitas langsung dari TUI/REPL
/skills find react
/skills find rust

# Install skill ke proyek (.agents/skills/) atau global (-g → ~/.agents/skills/)
/skills add vercel-labs/agent-skills/vercel-react-best-practices
/skills add owner/repo -g

# Hapus skill lokal / global
/skills remove vercel-react-best-practices
```

Format membuat skill kustom sendiri (`skills/my-skill/SKILL.md`):
```markdown
---
name: my-skill
description: Ringkasan singkat <= 200 karakter kapan skill ini harus dipakai.
---

# Panduan Eksekusi
- Tulis aturan, langkah kerja, dan standar verifikasi proyek di sini.
```

---

## 11 Built-in Agent Tools, Subagents & MCP Server

### 11 Built-in Tools
Tool & subagent read-only (`read_file`, `list_dir`, `glob`, `grep`, `skill`, `web_fetch`, `web_search`, serta `subagent` dengan `role: "explorer"` / `"reviewer"`) dieksekusi **secara paralel** ketika LLM meminta lebih dari satu sekaligus; tool mutasi/eksekusi (`write_file`, `edit_file`, `run_bash`, serta `subagent` `role: "worker"`) dijalankan **serial** dengan pencatatan checkpoint `/undo` otomatis sebelum menulis file, dan **unlimited rounds** secara default sehingga proyek besar selesai dalam satu giliran.

| Tool | Fungsi |
|---|---|
| `read_file` | Membaca isi file teks |
| `write_file` | Membuat atau menimpa file (otomatis menyimpan checkpoint sebelum edit) |
| `edit_file` | Mengganti potongan teks secara presisi dengan dukungan *whitespace-tolerant match* & pratinjau diff |
| `list_dir` | Menampilkan daftar file & direktori |
| `glob` | Mencari file berdasarkan pola glob (otomatis mematuhi `.gitignore`, melewati `.git`/`node_modules`/`target`) |
| `grep` | Pencarian regex cepat lintas file dengan filter `include` dan dukungan `.gitignore` |
| `run_bash` | Menjalankan perintah shell (`sh -c` di Unix, `cmd /S /C` di Windows) dengan live streaming, timeout, process-tree cleanup, dan opsi OS sandbox |
| `skill` | Memuat isi lengkap playbook skill secara on-demand |
| `web_fetch` | Mengambil & mengekstrak teks bersih dari halaman web dengan proteksi anti-SSRF |
| `web_search` | Mencari informasi web dengan batas aman |
| `subagent` | Menjalankan subagent terisolasi dengan jendela konteks mandiri (`explorer`, `reviewer` paralel-safe; `worker` penuh dengan checkpoint `/undo` & sandbox) |

### Integrasi MCP (Model Context Protocol — stdio)
`ferox` otomatis memuat server MCP dari `~/.config/ferox/mcp.json` (global) dan `<cwd>/.ferox/mcp.json` (per proyek). Semua tool dari server MCP terdaftar dengan prefiks `mcp__<server>__<tool>`.

Contoh `<cwd>/.ferox/mcp.json`:
```json
{
  "mcpServers": {
    "filesystem": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "."]
    },
    "custom-db": {
      "command": "python3",
      "args": ["scripts/mcp_db.py"],
      "env": {
        "DB_READONLY": "1"
      }
    }
  }
}
```
Jalankan `/mcp` untuk memeriksa status koneksi atau `/mcp reload` setelah mengubah file konfigurasi.

---

## Keamanan, Sandbox OS & Izin Granular

1. **Zero Hardcode & Penyimpanan Aman**: kredensial tidak pernah ditanam di kode; `~/.config/ferox/config.json` ditulis dengan permission `0600` di Unix.
2. **OS Sandbox (`--sandbox` / `/sandbox on`)**:
   - **macOS**: profil Seatbelt (`sandbox-exec`) — membatasi penulisan hanya ke direktori kerja (`cwd`) & direktori temp sandbox, serta memblokir pembacaan `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.netrc`.
   - **Linux**: isolasi namespace menggunakan Bubblewrap (`bwrap`) dengan root read-only dan bind write terbatas ke `cwd` & temp.
   - **Windows & Fallback**: kebijakan blokir jalur sensitif + penghapusan seluruh environment variable rahasia (`*_API_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, `AWS_*`, `OPENAI_*`, dll.) sebelum menjalankan subprocess + pembersihan process tree pada timeout/cancel.
3. **Proteksi Anti-SSRF**: `web_fetch` hanya mengizinkan `http`/`https` dan memblokir loopback, RFC1918, link-local / cloud metadata (`169.254.169.254`), CGNAT, dan IPv6 ULA termasuk lintas redirect HTTP.
4. **Aturan Izin Granular (`permissions.json`)**:
   Letakkan di `~/.config/ferox/permissions.json` (global) atau `<cwd>/.ferox/permissions.json` (proyek). Pola mendukung exact match dan wildcard `*`; aturan **`deny` selalu menang atas `allow`**:
   ```json
   {
     "allow": [
       "cargo test*",
       "cargo clippy*",
       "git status",
       "git diff*"
     ],
     "deny": [
       "rm -rf /*",
       "git push --force*",
       "curl * | sh"
     ]
   }
   ```
5. **Project Context Otomatis**: file `AGENTS.md`, `CLAUDE.md`, atau `GEMINI.md` di root workspace dibaca otomatis ke system prompt agar agent selalu mematuhi konvensi proyek Anda.

---

## Konfigurasi, File Lokal & Environment Variables

### Peta File Lokal
```text
~/.config/ferox/                  # (override lewat FEROX_HOME)
├── config.json                   # Provider, baseUrl, apiKey (chmod 600), model, sandbox, mode
├── permissions.json              # Aturan allow/deny perintah bash global
├── mcp.json                      # Konfigurasi server MCP global
├── history.txt                   # Riwayat prompt TUI/REPL persisten
├── sessions/<session-id>.json    # Riwayat percakapan tersimpan (/resume)
├── checkpoints/<session-id>/     # Snapshot file sebelum edit (/undo)
└── skills/<nama>/SKILL.md        # Skill kustom global

<proyek-anda>/
├── AGENTS.md / CLAUDE.md         # Aturan proyek (dimuat otomatis)
├── .ferox/
│   ├── permissions.json          # Aturan allow/deny khusus proyek
│   ├── mcp.json                  # Server MCP khusus proyek
│   └── skills/<nama>/SKILL.md    # Skill proyek tersembunyi
├── .agents/skills/<nama>/SKILL.md # Skill terpasang dari skills.sh
└── skills/<nama>/SKILL.md        # Skill proyek (prioritas tertinggi)
```

Contoh `~/.config/ferox/config.json`:
```json
{
  "provider": "openai",
  "baseUrl": "https://api.openai.com/v1",
  "apiKey": "sk-...",
  "model": "gpt-4o-mini",
  "sandbox": false,
  "mode": "auto",
  "autoCompactPct": 80
}
```

### Environment Variables

| Variable | Fungsi |
|---|---|
| `FEROX_HOME` | Override direktori dasar untuk `~/.config/ferox` dan `~/.agents/skills` (sangat berguna untuk isolasi profil/test) |
| `FEROX_PROVIDER` | Preset provider default jika `--provider` tidak diberikan |
| `FEROX_SANDBOX` | Set `1` untuk menyalakan OS sandbox secara default |
| `FEROX_RETRY_BASE_MS` | Jeda dasar (ms) auto-retry backoff untuk HTTP `408`/`429`/`5xx` (default `450`) |
| `FEROX_MAX_ROUNDS` | Batas maksimum ronde tool per giliran (`0` = unlimited, default `0`) |
| `FEROX_SEARCH_URL` | Override endpoint mesin pencari untuk `web_search` |
| `FEROX_SKILLS_API` | Override URL API pencarian `skills.sh` (default `https://skills.sh/api/search`) |
| `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `OPENROUTER_API_KEY`, `GROQ_API_KEY`, `DEEPSEEK_API_KEY` | API key masing-masing provider (alternatif dari penyimpanan di `config.json`) |

---

## Arsitektur & Pengembangan Lokal

Seluruh kode Rust dibangun dengan **Clean Architecture + Domain-Driven Design (4 lapisan ketat)** di [`Proyek/ferox/`](Proyek/ferox/), diaudit otomatis oleh CI & [`Tester/test_ferox_parity.mjs`](Tester/test_ferox_parity.mjs):

```text
ferox/
├── Proyek/ferox/                 # Aplikasi Rust utama
│   ├── Cargo.toml
│   ├── skills/                   # 20 Built-in Expert Skills (ditanam via include_str!)
│   ├── tests/                    # Unit & integration test Rust (parity_tests.rs)
│   └── src/
│       ├── domain/               # Lapisan 1: Entity, Value Object, Policy murni, Port Traits (0 I/O)
│       ├── application/          # Lapisan 2: Use Cases (run_turn, slash_commands, tool_registry, compact)
│       ├── infrastructure/       # Lapisan 3: Adapter I/O (OpenAI HTTP/SSE, FS, OS Sandbox, MCP, Skills, Config)
│       └── interfaces/           # Lapisan 4: Composition Root (container.rs) + TUI, REPL, Headless, Setup
├── Tester/
│   └── test_ferox_parity.mjs     # Black-box E2E, PTY TUI, & audit batas dependensi DDD 4 lapisan
├── install.sh                    # Installer 1-baris macOS & Linux
├── install.ps1                   # Installer 1-baris Windows PowerShell
└── .github/workflows/
    ├── ci.yml                    # CI 3-OS (ubuntu, macos, windows)
    └── release.yml               # Build & publish 5 target binary + SHA256SUMS pada tag v*
```

### Build & Validasi Lokal
```bash
# 1. Jalankan unit & integration tests Rust
cd Proyek/ferox
cargo test --all-targets

# 2. Strict lint (nol warning)
cargo clippy --all-targets -- -D warnings

# 3. Build binary release teroptimasi (LTO + strip)
cargo build --release

# 4. Jalankan black-box E2E, PTY TUI & audit DDD 4 lapisan (macOS/Linux + Node 22)
cd ../..
node Tester/test_ferox_parity.mjs
```

### Merilis Versi Baru
1. Naikkan `version` di `Proyek/ferox/Cargo.toml` lalu jalankan `cargo test` agar `Cargo.lock` sinkron.
2. Commit & push ke `master`, lalu buat dan push annotated tag `vX.Y.Z`:
   ```bash
   git tag -a v0.2.2 -m "Release ferox v0.2.2"
   git push origin v0.2.2
   ```
3. Workflow `.github/workflows/release.yml` otomatis membangun 5 arsip binary + `SHA256SUMS.txt` dan menerbitkannya ke GitHub Releases.

---

## Troubleshooting

- **`ferox: command not found` setelah install**:
  - macOS / Linux: tambahkan `export PATH="$HOME/.local/bin:$PATH"` ke `~/.zshrc` atau `~/.bashrc`, lalu buka terminal baru.
  - Windows: tutup dan buka kembali PowerShell/Windows Terminal agar perubahan **User PATH** aktif.
- **Ingin ganti provider, endpoint, API key, atau model**:
  - Ganti model cepat di dalam TUI: `/model`
  - Ganti provider / endpoint / API key: `ferox --setup`
  - Reset bersih dari nol: `ferox --reset` (atau `/reset` di dalam TUI/REPL)
- **Error `429 Too Many Requests` / timeout sementara**:
  - `ferox` otomatis melakukan retry dengan exponential backoff (menghormati header `Retry-After`).
- **Perintah `run_bash` atau streaming macet**:
  - Tekan **`Esc`** sekali di TUI untuk memutus stream dan menghentikan seluruh process group subprocess seketika tanpa merusak riwayat sesi.
- **Sandbox di Linux masih `policy-only`**:
  - Install `bubblewrap` (`sudo apt install bubblewrap` / `sudo pacman -S bubblewrap`) agar `ferox --sandbox` otomatis naik ke isolasi namespace penuh (`linux-bwrap`).

---

## Lisensi

[MIT License](LICENSE) — Copyright © 2026 **Fajri Abdurahmah Ghurri (FAJRIAG)**.
