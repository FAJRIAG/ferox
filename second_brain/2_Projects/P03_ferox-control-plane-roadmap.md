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

#### 1a. Permission Modes per sesi (ala T3)
- [ ] `domain/policy/security.rs`: enum `PermissionMode { Supervised, AutoAcceptEdits, FullAccess }` + integrasi dengan `evaluate_bash_permission` (mode hanya melonggarkan *edit file & command non-risky*; `deny` rule dan deteksi risky tetap menang di semua mode kecuali `FullAccess`).
- [ ] `domain/ports.rs`: tambah field `mode` pada `UserPreferences` (sudah ada, tinggal dipakai) + persist di `FileConfigStore`.
- [ ] `application/agent_session.rs`: mode aktif per sesi (bisa berubah via slash command, default dari prefs).
- [ ] `application/slash_commands.rs`: `/mode [supervised|auto|full]` + badge mode di top bar TUI.
- [ ] **Terkontrak**: perubahan mode di tengah turn hanya berlaku mulai ronde berikutnya (konsisten dengan invarian rollback).

#### 1b. Durable Message Queue (ala T3 "queue you can trust")
- [ ] `domain/conversation/session.rs`: tipe `QueuedMessage { id, text, attachments, steerable: bool, created_at }`.
- [ ] `application/agent_session.rs`: `steer_queue` yang kini ephemeral → queue persisten; operasi `edit`, `reorder`, `remove`.
- [ ] `infrastructure/persistence/file_session_repo.rs`: simpan queue bersama sesi (JSON) — survive restart; setelah restart queue menunggu konfirmasi resume (tidak auto-jalan).
- [ ] `application/run_turn.rs`: saat turn berakhir, drain queue dalam urutan; pesan baru saat turn aktif default *steer*, `Ctrl+Enter`/flag *queue* (perilaku default bisa dikonfigurasi di prefs, ala `Follow-up behavior`).
- [ ] `interfaces/tui`: UI antrean (edit/reorder/hapus) + indikator jumlah antrean di top bar.

#### 1c. Thread per Worktree
- [ ] `infrastructure/tools/` baru: `git_worktree.rs` (adapter: create/list/remove worktree, branch otomatis `ferox/<sessionId>`).
- [ ] `domain/ports.rs`: port `WorktreePort` (murni, mudah di-mock).
- [ ] `application/agent_session.rs`: opsi "jalan di worktree" saat `/new` atau `--worktree`; `cwd` sesi mengikuti worktree; checkpoint tetap bekerja (path relatif).
- [ ] Slash command `/worktree [new|list|remove|prune]`; konfirmasi penuh sebelum remove (data loss = forbidden default).
- **Catatan**: worktree hanya untuk repo git; non-git jatuh kembali ke checkout biasa dengan pesan jelas.

#### 1d. `delegate_task` Multi-Provider/Model
- [ ] `application/subagent.rs`: extend `run_worker_subagent`/`run_readonly_subagent` agar argumen `provider`/`model` opsional → child memakai `LlmPort` berbeda yang dibuat dari `resolve_provider`.
- [ ] `application/tool_registry.rs`: skema tool `subagent` + case `action: "delegate"` dengan parameter provider/model/role.
- [ ] `infrastructure/config/providers.rs`: sudah punya registry — tidak perlu perubahan selain penggunaan ulang.
- [ ] **Terkontrak**: child agent tidak boleh mendapat instruksi memanggil tool subagent (pola `include_subagent_rule=false` yang sudah ada).
- **Selesai bila (Fase 1)**: `cargo test` + clippy + `node Tester/test_ferox_parity.mjs` hijau; test parity baru untuk queue persisten, mode izin, worktree, dan delegate; digest sesi dibuat.

### Fase 2 — Ketahanan & Kontrol Turn → rilis `v0.4.0`
- [ ] **Checkpoint berbasis hidden git refs**: simpan snapshot turn sebagai ref `refs/ferox/<sessionId>/<n>` (tidak menambah commit di branch user) di adapter baru `infrastructure/persistence/git_checkpoint_repo.rs` di belakang `CheckpointStorePort` yang sudah ada; fallback ke format file saat non-git.
- [ ] **Fork any thread**: `/fork [turn-n]` — salin riwayat sampai turn ke sessionId baru; merge-back konteks manual via `/merge <sessionId>` (menyisipkan ringkasan, bukan replay mentah).
- [ ] **Auto-resume saat usage limit**: deteksi respons 429/limit-reset di `openai_client.rs` → `run_turn` menjadwalkan resume pada waktu reset (persist intent agar survive restart); opsi snooze.
- [ ] **Scheduled tasks**: `domain/` murni untuk definisi jadwal + `infrastructure/` daemon ringan (tokio interval) yang memicu headless turn `ferox -p` per jadwal; `/schedule add|list|remove`.
- **Selesai bila**: revert checkpoint terkoordinasi dengan percakapan (rollback conversation dulu, baru filesystem — atau tolak revert bila tidak bisa), queue & checkpoint tidak saling menabrak saat turn settle.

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
