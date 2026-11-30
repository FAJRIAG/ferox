# agentcli — Multi-IDE Universal Rules

Standar AI yang mengikat **Cursor, Claude Code, Windsurf, dan Antigravity** pada seluruh repositori ini.

Proyek: **`agentcli`** — universal agentic CLI (Node.js ESM, Node >= 20) yang mendukung provider apa pun yang kompatibel OpenAI (OpenAI, Anthropic, Gemini, OpenRouter, Groq, Ollama, ...).

## Partisi Fisik 3-Tier (WAJIB)

```
agentcli/
├── Proyek/agentcli/  ➡️ WORKSPACE EKSEKUSI APLIKASI
├── Tester/           ➡️ SANDBOX PENGUJIAN
└── second_brain/     ➡️ LIVING OPERATIONS & KNOWLEDGE BASE
```

| Partisi | Isi yang boleh | Isi yang dilarang |
|---|---|---|
| `Proyek/agentcli/` | `src/`, `bin/`, `skills/`, `package.json`, config runtime | Dokumen desain, skrip test ad-hoc, catatan meeting |
| `Tester/` | Skrip validator `test_agentcli_*.mjs`, payload test, environment simulasi | Kode produksi, fixture permanen tanpa nama jelas |
| `second_brain/` | Dokumen: digest, roadmap, SOP, PRD/BRD | Kode eksekusi, file build, artifact binary |

## Aturan Penempatan File

1. **Kode baru** → `Proyek/agentcli/src/<lapisan>/` sesuai arsitektur Clean Architecture + DDD (lihat di bawah).
2. **Skrip pengujian** → `Tester/` dengan penamaan `test_agentcli_<domain>_<intent>.mjs`.
3. **Dokumen spesifikasi baru** → `second_brain/4_Resources/`.
4. **Log/audit sesi kerja** → `second_brain/1_Digest/` dengan format `YYYY-MM-DD_<topik>.md`.
5. **Roadmap/proyek aktif** → `second_brain/2_Projects/P0N_<nama>.md`; jangan edit proyek lain tanpa alasan eksplisit.
6. **SOP operasional** → `second_brain/3_Areas/`.

## Arsitektur: Clean Architecture + DDD (4 Lapisan)

Blueprint lengkap: `second_brain/4_Resources/agentcli_architecture_ddd.md`.

| Lapisan | Lokasi | Boleh mengimpor | Dilarang mengimpor |
|---|---|---|---|
| Domain | `src/domain/**` | `domain/**` saja | `node:*`, `react`, `ink`, `application/`, `infrastructure/`, `interfaces/` |
| Application | `src/application/**` | `domain/**`, `application/**` | `node:*`, `react`, `ink`, `infrastructure/`, `interfaces/` |
| Infrastructure | `src/infrastructure/**` | `domain/**`, `infrastructure/**`, Node stdlib | `react`, `ink`, `application/`, `interfaces/` |
| Interfaces | `src/interfaces/**` | Semua lapisan (Composition Root + Delivery) | — |

Aturan dependensi ini **diaudit otomatis** oleh `Tester/test_agentcli_architecture.mjs` — jangan dilanggar.

## Konvensi Teknis

- **Runtime**: Node.js >= 20, ESM murni (`"type": "module"`), tanpa TypeScript.
- **Dependensi runtime**: `ink` + `react` (TUI) dan `ink-spinner`; `esbuild` hanya devDependency untuk bundling TUI.
- **Entry point**: `bin/agentcli.js` (REPL/headless) dan `bin/agentcli-tui.js` (TUI) — keduanya shell tipis ke `src/interfaces/cli/`.
- **Composition Root**: seluruh wiring adapter → use case hanya di `src/interfaces/cli/container.js`.
- **Satu jalur eksekusi**: REPL, TUI, dan Headless wajib memakai `runTurn()` dan `dispatchSlashCommand()`; jangan duplikasi agent loop atau slash command.
- **Tool baru**: adapter I/O di `src/infrastructure/tools/` → daftarkan di `src/application/tool-registry.js` → sambungkan di `container.js`.
- **Antarmuka baru**: folder baru di `src/interfaces/<nama>/` yang memanggil `createAgentSession()`, `dispatchSlashCommand()`, `runTurn()`; jangan sentuh `domain/`, `application/`, `infrastructure/`.
- **Build TUI**: `npm run build` di `Proyek/agentcli` (menghasilkan `src/interfaces/tui/tui.mjs`).

## Validasi Wajib Setelah Perubahan

```bash
cd Proyek/agentcli && npm run build
node Tester/test_agentcli_architecture.mjs
```

Plus skrip `Tester/test_agentcli_*.mjs` yang relevan dengan area yang diubah.

## Aturan Kerja AI

- Baca dulu file relevan sebelum mengedit; jangan menebak struktur.
- Satu perubahan = satu tujuan; jangan campur refactor dengan fitur.
- File yang dibuat harus langsung di partisi yang benar — tidak ada file "sementara" di root.
- Setelah selesai sesi kerja signifikan, buat ringkasan di `second_brain/1_Digest/`.
- Jangan pernah commit `.env`, secret, API key, atau payload berisi kredensial.
