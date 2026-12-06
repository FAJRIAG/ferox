# P03 — Evolusi `ferox` ke Arah Control Plane (Terinspirasi T3 Code)

- **Status**: Draft — menunggu review & approval
- **Tanggal**: 2026-12-07
- **Workspace**: `Proyek/ferox/`
- **Referensi**: https://github.com/pingdotgg/t3code (MIT — konsep diadopsi, bukan fork; branding ferox tetap)

---

## 1. Konteks & Posisi

**T3 Code bukan harness agent** — ia adalah *control plane* yang men-drive harness lain (Claude Code, Codex, OpenCode, ...) lewat protokol ACP, lalu menyatukannya dalam satu server + klien desktop/web/mobile.

**ferox adalah harness** (setara Claude Code). Maka strategi adopsi kita: **petik konsep orkestrasinya**, bukan meniru posisinya. ferox tetap satu binary Rust; konsep T3 diadopsi bertahap mengikuti Clean Architecture + DDD yang sudah berdiri.

### Prinsip adopsi
1. **Satu jalur eksekusi tetap sakral** — semua fitur baru harus lewat `run_turn()` + `dispatch_slash_command()`; tidak ada loop agent kedua.
2. **Antarmuka baru = folder baru** di `src/interfaces/<nama>/` — domain/application/infrastructure tidak boleh tahu keberadaan UI/server.
3. **State orkestrasi = domain murni** — queue, mode izin, dan siklus thread ditempatkan di `domain/` + `application/` agar dapat diuji tanpa I/O.
4. **Tidak menambah dependency berat** sebelum fitur inti stabil (axum dsb. hanya masuk di Fase 3).

---

## 2. Fase & Task Breakdown

### Fase 0 — Gerbang Kualitas (prasyarat)
- [ ] Selesaikan audit bug-hunt area kritis (`security.rs`, `os_sandbox.rs`, `openai_client.rs`, `run_turn.rs`/`agent_session.rs`, `fs_tools.rs`, `tui/app.rs`) dan tuntaskan temuan P0/P1 sebelum membangun di atasnya.
- [ ] Update `second_brain/4_Resources/ferox_architecture_ddd.md` ke realitas Rust (saat ini masih menyebut struktur JS `agentcli` lama).
- **Selesai bila**: audit ditutup tanpa temuan P0/P1 terbuka + doc arsitektur akurat.

### Fase 1 — Penguatan Inti Harness → rilis `v0.3.0`
Prioritas value-per-effort tertinggi; semua langsung terasa di TUI/REPL tanpa UI baru.
**STATUS: ✅ SELESAI (2026-12-07, branch `dev`) — commit `4923f72` (1a), `09a2dd2` (1b), `63e9f5d` (1c), `41d6721` (1d).**

#### 1a. Permission Modes per sesi (ala T3) — ✅
- [x] `domain/policy/security.rs`: `PermissionMode { Supervised, AutoAcceptEdits, FullAccess }` + `evaluate_bash_permission_with_mode` (deny SELALU menang; Ask dilonggaran hanya di FullAccess).
- [x] `agent_session`: `permission_mode` dari `prefs.mode` (nilai legacy `confirm`/`auto` tetap ke-parse) + `set_mode()` persist.
- [x] `fs_tools`: auto-accept edit di mode auto; **rail luar-cwd tetap menanya di AutoAcceptEdits** (hanya FullAccess yang bebas prompt).
- [x] `/mode [supervised|auto-edit|auto]` + Shift+Tab siklus 3 mode; sumber kebenaran tunggal = `session.permission_mode` (TUI, subagent foreground/paralel/background semuanya nurun dari sana).

#### 1b. Durable Message Queue (ala T3 "queue you can trust") — ✅
- [x] `SessionRecord.queued` (backward compatible); `save()` persist antrean, `resume()` memuat kembali — **menunggu konfirmasi, tidak auto-jalan**.
- [x] `/queue list|add|run|remove|move|clear` + `SlashAction::RunPrompt` (TUI & REPL).
- [x] Steered message di-requeue saat turn gagal/rollback (tidak hilang).

#### 1c. Thread per Worktree — ✅
- [x] `WorktreePort` (domain) + `GitWorktree` (infrastructure): create idempotent di `~/.config/ferox/worktrees/<session>` dengan branch `ferox/<session>`; list `--porcelain`; remove menolak worktree kotor; prune.
- [x] `/worktree new|list|remove|prune`; `new` memindahkan cwd sesi via `change_dir()` — semua tool, checkpoint, dan sandbox mengikuti; checkout utama tidak tersentuh.
- [x] Test integrasi git asli membuktikan isolasi (tulis di worktree → status repo utama tetap bersih).

#### 1d. `delegate_task` Multi-Provider/Model — ✅
- [x] `LlmFactoryPort` (domain) + `PrefsLlmFactory` (infrastructure) — client child dari prefs + override.
- [x] Tool `subagent` menerima `provider`/`model` opsional; foreground, paralel, dan background semuanya hormat; BG gagal cepat dengan progress error.

### Fase 2 — Ketahanan & Kontrol Turn → rilis `v0.4.0`
**STATUS: ✅ SELESAI (2026-12-07, branch `dev`) — commit `5bcb444` (2a), `715d51d` (2b), `fd4b154` (2c), `6e76226` (2d).**
- [x] **Checkpoint berbasis hidden git refs**: `GitCheckpointStore` di belakang `CheckpointPort` — snapshot per turn di `refs/ferox/<session>/<id>` (metadata JSON di commit message, blob pre-write binary-safe, parent chain untuk diff), HEAD branch user terbukti tidak pernah bergerak; auto-dipilih di dalam repo git, `FileCheckpointStore` fallback non-git; prune >30; undo memulihkan tree + menghapus file captured-new + memangkas percakapan.
- [x] **Fork any thread**: `/fork [no-turn]` — salin riwayat ke sessionId baru, sesi aktif pindah ke fork (checkpoint/usage segar, durable queue ikut), sesi asli tetap utuh. (merge-back konteks: menyusul bila dibutuhkan.)
- [x] **Auto-resume saat usage limit**: `LlmPort::last_usage_limit_reset()` (Retry-After / X-RateLimit-Reset) + `PendingResume` persist di `pending_resume.json` — TUI ticker & REPL menjalankan ulang prompt tersimpan saat waktu reset tiba; Esc membatalkan intent.
- [x] **Scheduled tasks**: `domain/schedule.rs` murni (`HH:MM` harian / `every Nm|Nh`) + `/schedule add|list|run|remove` + eksekusi in-app (TUI ticker / REPL loop; prompt ekstra masuk durable queue). Daemon background = opsi masa depan.

### Fase 3 — `ferox serve` + Web UI → rilis `v0.5.0` (BESAR)
- [ ] Antarmuka baru `src/interfaces/server/` — **satu-satunya** tempat HTTP/WS: axum + tokio-tungstenite; memanggil `createAgentSession()`/`run_turn()`/`dispatch_slash_command()` persis seperti TUI/REPL.
- [ ] `TurnEvent` (sudah event-driven!) di-stream langsung sebagai WS events — ini aset arsitektur terbesar kita untuk fase ini.
- [ ] Session ports dibagi state: sesi aktif di-mutex per thread; multi-thread = multi `AgentSession`.
- [ ] Web UI minimal: daftar sesi, chat streaming, approval prompt (confirm), diff viewer, status tool — dibuat statis & disajikan dari binary (tanpa Node).
- [ ] `ferox serve --host --port`; binding default `127.0.0.1` (tidak pernah expose tanpa opt-in).
- **Selesai bila**: REPL, TUI, Headless, dan Server semua memakai jalur eksekusi identik (audit parity diperluas).

### Fase 4 — Remote Access & Mobile (stretch, evaluasi ulang nanti)
- [ ] Pairing code + token per device, approval dari jarak jauh untuk `ConfirmFn`.
- [ ] Relay/notifikasi opsional (self-hostable; T3 relay adalah infra mereka — kita buat milik sendiri atau lewat Tailscale saja).
- **Keputusan ditunda** sampai Fase 3 terbukti stabil.

---

## 3. Risiko & Mitigasi

| Risiko | Mitigasi |
|---|---|
| Queue/checkpoint race saat turn settle | Ikuti pola T3: *turn berakhir* ≠ *settle*; checkpoint commit sebagai effect setelah turn, reader memperlakukan checkpoint pending sampai commit |
| `deny` rule terlewati karena mode FullAccess | `deny` eksplisit user **selalu** menang di semua mode; mode hanya mengubah default confirm |
| Data loss via worktree remove | Konfirmasi eksplisit + deteksi uncommitted changes + tolak bila kotor |
| Server membuka permukaan serangan | Bind localhost default, auth token wajib untuk non-localhost, sandbox tetap aktif |
| Scope creep (T3 = 17k commits) | Fase dipotong tajam; tiap fase rilis versi; Fase 4 tidak dimulai sebelum 1–3 stabil |

---

## 4. Validasi Wajib (setiap fase, tidak berubah)

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cd Proyek/ferox && cargo test && cargo clippy --all-targets -- -D warnings && cargo build --release
cd ../.. && node Tester/test_ferox_parity.mjs
```

Tambah per fase: test parity khusus (queue persisten, permission mode, worktree, delegate, git-ref checkpoint, server handshake).
