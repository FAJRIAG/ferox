# DagangBot — Multi-IDE Universal Rules

Standar AI yang mengikat **Cursor, Claude Code, Windsurf, dan Antigravity** pada seluruh repositori ini.

## Partisi Fisik 3-Tier (WAJIB)

```
dagangbot/
├── Proyek/        ➡️ WORKSPACE EKSEKUSI APLIKASI (Developer)
├── Tester/        ➡️ SANDBOX PENGUJIAN
└── second_brain/  ➡️ LIVING OPERATIONS & KNOWLEDGE BASE
```

| Partisi | Isi yang boleh | Isi yang dilarang |
|---|---|---|
| `Proyek/` | Kode aplikasi, migrations, docker-compose, config runtime | Dokumen desain, skrip test ad-hoc, catatan meeting |
| `Tester/` | Skrip validator, payload test, environment simulasi | Kode produksi, fixture permanen tanpa nama jelas |
| `second_brain/` | Dokumen: digest, roadmap, SOP, PRD/BRD | Kode eksekusi, file build, artifact binary |

## Aturan Penempatan File

1. **Kode baru** → `Proyek/backend/`, `Proyek/frontend/`, atau `Proyek/database/` sesuai lapisan.
2. **Skrip pengujian** → `Tester/` dengan penamaan `test_<domain>_<intent>.<ext>`.
3. **Dokumen spesifikasi baru** → `second_brain/4_Resources/` (PRD teknis) atau BRD bisnis terpisah jelas.
4. **Log/audit sesi kerja** → `second_brain/1_Digest/` dengan format `YYYY-MM-DD_<topik>.md`.
5. **Roadmap/proyek aktif** → `second_brain/2_Projects/P0N_<nama>.md`; jangan edit proyek lain tanpa alasan eksplisit.
6. **SOP operasional** → `second_brain/3_Areas/`.

## Konvensi Teknis

- **Backend**: Go + chi router; job async via Asynq; gateway WhatsApp & RAG Engine sebagai service terpisah.
- **Frontend**: Next.js 16 + React 19 + TypeScript; dashboard multi-tenant.
- **Database**: PostgreSQL 16 + pgvector; **migration aktif hanya di `Proyek/backend/migrations/`** — `Proyek/database/` adalah legacy reference, jangan ditulis.
- **Infra lokal**: `docker-compose.yml` (PostgreSQL 16 + pgvector, Redis 7).

## Aturan Kerja AI

- Baca dulu file relevan sebelum mengedit; jangan menebak struktur.
- Satu perubahan = satu tujuan; jangan campur refactor dengan fitur.
- File yang dibuat harus langsung di partisi yang benar — tidak ada file "sementara" di root.
- Setelah selesai sesi kerja signifikan, buat ringkasan di `second_brain/1_Digest/`.
- Jangan pernah commit `.env`, secret, atau payload berisi kredensial.
