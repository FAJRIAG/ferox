# Digest — 2026-11-30 (sesi 4)

## Ses: Skills ala free-pi-cli + perbaikan TUI

Referensi: [free-pi-cli](https://github.com/dennisonbertram/free-pi-cli) — agent wrapper yang mendukung `skills/<nama>/SKILL.md` dengan frontmatter `name` + `description`. Pola yang sama diadopsi: daftar skill selalu ada di system prompt (murah), isi penuh dimuat on-demand lewat tool `skill`.

### Slice 1 — Modul skills (`src/skills.js`, `src/prompt.js`)
- `parseFrontmatter` minimal (bukan YAML penuh): `key: value` per baris.
- `discoverSkills(cwd)` memindai 3 sumber berurutan, nama sama → sumber pertama menang (proyek menimpa global):
  1. `<cwd>/skills/<nama>/SKILL.md`
  2. `<cwd>/.agentcli/skills/<nama>/SKILL.md`
  3. `~/.config/agentcli/skills/<nama>/SKILL.md`
- `buildSystem(cwd)` menambahkan katalog `- nama: deskripsi` ke system prompt; isi tidak dimuat di sini.

### Slice 2 — Tool `skill` (`src/tools.js`)
- Tool ke-8 di `TOOL_DEFS`; `executeTool('skill')` mengembalikan body markdown tanpa frontmatter.
- Nama tidak dikenal → pesan error berisi daftar nama valid (model sering salah ketik / memakai nama folder).

### Slice 3 — Perintah lokal
- REPL: `/skills` (daftar + sumber) dan `/skills <nama>` (cetak isi); masuk `/help`.
- TUI: perintah yang sama, hasilnya jadi blok assistant; `/clear` kini me-*rebuild* system prompt (skill/AGENTS.md baru ikut terbaca), tidak lagi memakai konstanta lama.

### Slice 4 — Skill contoh
- `Proyek/agentcli/skills/long-jobs/SKILL.md` — adaptasi dari free-pi-cli, disesuaikan dengan batas `run_bash` agentcli (timeout 60 dtk, output 1 MB) sehingga job panjang wajib background + log + PID.

### Slice 5 — Bug TUI ditemukan & diperbaiki
- **Input mati total**: komponen `TextInput` didefinisikan tapi tidak pernah di-mount. TUI tampil normal, ketikan tidak masuk. Fix: mount di dalam kotak input.
- **Enter tidak submit di PTY/pipe**: Ink menerima satu chunk `"abc\r"` sebagai *satu* event (`key.return=false`). Fix: pecah chunk pada `\r`/`\n` pertama, teks sebelum newline disubmit.
- **REPL EOF menggantung**: readline/promises membiarkan `question()` pending saat stdin habis → `unsettled top-level await` + exit 1. Fix: `question()` di-race dengan event `close` (resolve `null` → loop berhenti), tanpa `process.exit`, supaya output yang masih ter-buffer di pipe tidak terpotong.

### Slice 6 — Streaming di TUI
- `App` menerima prop `stream` (default true); `main.js` dan `bin/agentcli-tui.js` meneruskan `--no-stream` agar provider tanpa SSE tetap bisa dipakai.
- Teks delta dirender di area dinamis (`StreamingBlock`, border hijau + kursor `▋`), bukan `Static` yang append-only. Flush di-throttle ~60ms agar Ink tidak render puluhan kali/detik.
- Tiap akhir ronde: teks streaming difinalisasi ke `Static` **sebelum** blok tool push, supaya urutan kronologis; timer flush dibatalkan saat reset/unmount.
- Jalur error membuang teks parsial lalu menampilkan blok error.

### Verifikasi
- Unit: discover (proyek+global), override proyek menang, `loadSkill`, tool `skill` (sukses + nama salah), katalog muncul di system prompt.
- E2E headless dengan server LLM stub: ronde 1 model memanggil `skill(long-jobs)`, ronde 2 menerima body lengkap sebagai message `role:"tool"`.
- REPL via pipe: `/skills`, `/skills long-jobs`, `/help`, `/exit` — output benar, exit 0.
- TUI komponen: stdin TTY palsu (`read()` + event `readable`) — `/help`, `/skills`, `/skills long-jobs`, `/model`, `/clear` semua ter-render.
- TUI streaming: delta `par` tampil live + kursor saat gate belum dibuka (spinner tersembunyi), delta `tial` menyusul, blok final masuk `Static`, kursor hilang, input aktif lagi; `stream:false` → `onDelta` tidak dikirim dan jawaban penuh dirender.
- TUI PTY nyata (`Tester/test_tui_render.mjs` lewat `script`): `hello` → `echo: hello`; `use-skill` → tool `skill` jalan dan body ter-render; `/skills`, `/help`, `/exit` exit 0.

### File
- Baru: `src/skills.js`, `skills/long-jobs/SKILL.md`, `Tester/test_tui_render.mjs`.
- Diubah: `src/tools.js`, `src/prompt.js`, `src/repl.js`, `src/tui.jsx` (+ `src/tui.mjs` hasil build), `src/main.js`.

### Gap lanjutan (tuntas di sesi 5 → `2026-11-30_agentcli-parity.md`)
- [x] Persistensi sesi (`/resume`, `/sessions`, `--resume`).
- [x] `web_fetch`/`web_search`, MCP stdio (`/mcp`), checkpointing/undo (`/checkpoints`, `/undo`).
- [x] `/model` picker & filter interaktif di TUI.
- [x] Sandbox `run_bash` (`--sandbox`, `/sandbox`), statistik token/biaya (`/stats`, `/cost`), `/compact`.
