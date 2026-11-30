# ferox — Multi-IDE Universal Rules

Standar AI yang mengikat **Cursor, Claude Code, Windsurf, dan Antigravity** pada seluruh repositori ini.

Proyek: **`ferox`** (*Fe₂O₃* — besi oksida inti Planet Mars & Rust) — universal agentic CLI (**Rust native binary**, single executable) yang mendukung provider apa pun yang kompatibel OpenAI (OpenAI, Anthropic, Gemini, OpenRouter, Groq, DeepSeek, Ollama, ...).

> Catatan: Seluruh pengembangan aktif dan binary global (`/opt/homebrew/bin/ferox` & `ferox-tui`) berada murni di **`Proyek/ferox/`**.

## Partisi Fisik 3-Tier (WAJIB)

```
ferox/
├── Proyek/ferox/   ➡️ WORKSPACE EKSEKUSI APLIKASI UTAMA (Rust)
├── Tester/         ➡️ SANDBOX PENGUJIAN
└── second_brain/   ➡️ LIVING OPERATIONS & KNOWLEDGE BASE
```

| Partisi | Isi yang boleh | Isi yang dilarang |
|---|---|---|
| `Proyek/ferox/` | `Cargo.toml`, `src/`, `tests/`, `skills/` | Dokumen desain, skrip test ad-hoc, catatan meeting |
| `Tester/` | Skrip validator `test_ferox_*.mjs`, payload test, environment simulasi | Kode produksi, fixture permanen tanpa nama jelas |
| `second_brain/` | Dokumen: digest, roadmap, SOP, PRD/BRD | Kode eksekusi, file build, artifact binary |

## Aturan Penempatan File

1. **Kode baru** → `Proyek/ferox/src/<lapisan>/` sesuai arsitektur Clean Architecture + DDD (lihat di bawah).
2. **Unit/integrasi Rust** → `Proyek/ferox/tests/`; **uji parity/PTY/DDD** → `Tester/test_ferox_<intent>.mjs`.
3. **Dokumen spesifikasi baru** → `second_brain/4_Resources/`.
4. **Log/audit sesi kerja** → `second_brain/1_Digest/` dengan format `YYYY-MM-DD_<topik>.md`.
5. **Roadmap/proyek aktif** → `second_brain/2_Projects/P0N_<nama>.md`; jangan edit proyek lain tanpa alasan eksplisit.
6. **SOP operasional** → `second_brain/3_Areas/`.

## Arsitektur: Clean Architecture + DDD (4 Lapisan)

Blueprint lengkap: `second_brain/4_Resources/ferox_architecture_ddd.md`.

| Lapisan | Lokasi | Boleh mengimpor | Dilarang mengimpor |
|---|---|---|---|
| Domain | `src/domain/**` | `domain/**` + std pure (`serde`, `regex`, `globset`, `similar`) | `tokio`, `reqwest`, `std::fs`, `std::process`, `ratatui`, `crossterm`, `rustyline`, `application/`, `infrastructure/`, `interfaces/` |
| Application | `src/application/**` | `domain/**`, `application/**` | `tokio`, `reqwest`, `std::fs`, `std::process`, `ratatui`, `crossterm`, `rustyline`, `infrastructure/`, `interfaces/` |
| Infrastructure | `src/infrastructure/**` | `domain/**`, `infrastructure/**`, I/O & HTTP crates | `ratatui`, `crossterm`, `rustyline`, `application/`, `interfaces/` |
| Interfaces | `src/interfaces/**` | Semua lapisan (Composition Root + Delivery) | — |

Aturan dependensi ini **diaudit otomatis** oleh `Tester/test_ferox_parity.mjs` — jangan dilanggar.

## Konvensi Teknis

- **Toolchain**: Rust (`rustc`/`cargo` di `$HOME/.cargo/bin`), edition 2021.
- **Stack utama**: `tokio`, `clap`, `reqwest` (`rustls-tls`), `serde`/`serde_json`, `ratatui` + `crossterm` (TUI), `rustyline` (REPL), `similar`, `regex`, `globset`, `walkdir`.
- **Entry point**: `src/main.rs` → `src/interfaces/cli/entry.rs` (TUI default pada TTY, `--repl`, atau `-p` headless).
- **Global CLI**: `/opt/homebrew/bin/ferox` dan `/opt/homebrew/bin/ferox-tui` → symlink ke `Proyek/ferox/target/release/ferox`.
- **Konfigurasi lokal**: `~/.config/ferox/` (`FEROX_HOME` untuk override), `.ferox/` (per-proyek), plus `.agents/skills/` & `~/.agents/skills/` (standar `skills.sh`).
- **Composition Root**: seluruh wiring adapter → use case hanya di `src/interfaces/cli/container.rs`.
- **Satu jalur eksekusi**: REPL, TUI, dan Headless wajib memakai `run_turn()` dan `dispatch_slash_command()`; jangan duplikasi agent loop atau slash command.
- **Tool baru**: adapter I/O di `src/infrastructure/tools/` → trait di `src/domain/ports.rs` → daftarkan di `src/application/tool_registry.rs` → sambungkan di `container.rs`.
- **Antarmuka baru**: modul baru di `src/interfaces/<nama>/` yang memanggil `create_agent_session()`, `dispatch_slash_command()`, `run_turn()`; jangan sentuh `domain/`, `application/`, `infrastructure/`.

## Validasi Wajib Setelah Perubahan

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cd Proyek/ferox && cargo test && cargo clippy --all-targets -- -D warnings && cargo build --release
cd ../.. && node Tester/test_ferox_parity.mjs
```

## Aturan Kerja AI

- Baca dulu file relevan sebelum mengedit; jangan menebak struktur.
- Satu perubahan = satu tujuan; jangan campur refactor dengan fitur.
- File yang dibuat harus langsung di partisi yang benar — tidak ada file "sementara" di root.
- Setelah selesai sesi kerja signifikan, buat ringkasan di `second_brain/1_Digest/`.
- Jangan pernah commit `.env`, secret, API key, atau payload berisi kredensial.
