# Digest Sesi — Pemahaman Project, Audit Awal & Roadmap T3-Style (`ferox` v0.2.8)

Tanggal: `2026-12-07`
Status: **Roadmap dibuat (draft, menunggu approval)** — belum ada perubahan kode.

---

## 1. Pemahaman Project (snapshot awal sesi)

- **ferox (Fe₂O₃) v0.2.8** — universal agentic coding CLI, single binary Rust (~5,5 MB), OpenAI-compatible provider mana pun.
- Partisi repo 3-tier: `Proyek/ferox/` (kode), `Tester/` (sandbox uji), `second_brain/` (KB).
- Arsitektur: Clean Architecture + DDD 4 lapisan —
  - `src/domain/` (murni, 0 I/O): `conversation/`, `policy/`, `skill.rs`, `ports.rs`
  - `src/application/`: `agent_session.rs`, `run_turn.rs`, `slash_commands.rs`, `tool_registry.rs`, `subagent.rs`, `compact_history.rs`
  - `src/infrastructure/`: `openai_client.rs`, `fs_tools.rs`, `os_sandbox.rs`, `web_client.rs`, `mcp/`, `persistence/`, `skills/`, `updater/`, `config/`
  - `src/interfaces/`: `cli/container.rs` (Composition Root), `tui/` (ratatui), `repl.rs` (rustyline), `headless.rs`
- Aturan kunci: satu jalur eksekusi (`run_turn()` + `dispatch_slash_command()`), tool baru = adapter → port → registry → container, antarmuka baru = folder `interfaces/<nama>/`.
- Git: `master` clean = `origin/master`, commit terakhir `chore(release): bump ferox to v0.2.8`.

## 2. Hasil Cek Kesehatan

- `cargo test`: **9 passed, 0 failed** (0.83s)
- `cargo clippy --all-targets -- -D warnings`: **0 error, 0 warning**
- Audit bug-hunt area kritis (security, sandbox, SSE client, run_turn/agent_session, fs_tools, tui/app): **subagent berjalan di background — hasil belum masuk saat digest ini ditulis.** Tindak lanjut: catat temuan + tuntaskan P0/P1 (Fase 0 roadmap).
- Catatan: `second_brain/4_Resources/ferox_architecture_ddd.md` masih memakai penamaan JS `agentcli` lama → perlu di-update ke realitas Rust.

## 3. Riset T3 Code & Keputusan

- **T3 Code (pingdotgg, MIT) BUKAN harness** — ia *control plane* yang men-drive harness lain (Claude Code, Codex, OpenCode) via ACP dengan server + klien desktop/web/mobile.
- **ferox = harness** (setara Claude Code). Strategi: **adopsi konsep orkestrasi**, bukan tiru posisi; bukan fork (branding tetap ferox).
- Konsep diadopsi bertahap: permission modes, durable queue, worktree threads, delegate_task, git-ref checkpoints, fork thread, auto-resume usage limit, `ferox serve` + web UI, remote access (ditunda).
- **Keputusan user**: buat roadmap/PRD dulu sebelum ngoding.

## 4. Roadmap Resmi

📄 **`second_brain/2_Projects/P03_ferox-control-plane-roadmap.md`** (sumber kebenaran — rincian lengkap ada di sana).

| Fase | Rilis | Isi |
|---|---|---|
| 0 | — | Gerbang kualitas: tutup audit bug + update doc arsitektur |
| 1 | v0.3.0 | Permission modes (`/mode`), durable queue (survive restart, edit/reorder/steer), thread per worktree, `delegate_task` multi-provider |
| 2 | v0.4.0 | Checkpoint via hidden git refs, `/fork` + merge-back, auto-resume usage limit, scheduled tasks |
| 3 | v0.5.0 | `ferox serve` (HTTP/WS + web UI dari binary, bind 127.0.0.1 default) |
| 4 | stretch | Remote access/mobile — keputusan ditunda |

Keputusan desain terkunci: `deny` rule user selalu menang di semua mode; turn berakhir ≠ settle (checkpoint sebagai effect pasca-turn); FullAccess tetap hormati deny eksplisit.

## 5. Alur Runtime Fitur Fase 1 (catatan desain)

### A. Permission Mode
`/mode auto` → `slash_commands.rs` → `AgentSession.set_mode()` → persist prefs. Saat tool dieksekusi: `run_turn` → `execute_tool` → `evaluate_bash_permission(mode, PermissionRules)` (murni di `domain/policy/security.rs`). Deny selalu menang; mode hanya melonggarkan default confirm.

### B. Durable Queue
Pesan saat turn aktif → `AgentSession.enqueue()` → disimpan bersama sesi (JSON) → survive restart (menunggu konfirmasi resume). Turn berakhir → drain queue berurutan: steerable → steer, selesai → jadi turn baru.

### C. Thread per Worktree
`/worktree new` → `WorktreePort` (trait murni) → `git_worktree.rs` (`git worktree add .ferox-wt/<id> -b ferox/<id>`) → `AgentSession.change_dir()`. Checkpoint/`/undo`/`/diff` tetap jalan via path relatif. Non-git = fallback checkout biasa.

### D. delegate_task
Tool `subagent {action:"delegate", provider, model, task}` → `resolve_provider()` → `LlmPort` baru untuk child → `run_turn()` rekursif dengan prompt tanpa tool subagent (`include_subagent_rule=false`) → hasil jadi `ToolResult` parent.

### E. ferox serve (Fase 3)
`interfaces/server/` (folder baru, satu-satunya pemilik HTTP/WS) → `create_agent_session()`/`run_turn()` → `TurnEvent` di-stream langsung sebagai WS events. Aset kunci: `TurnEvent` + callback sudah event-driven sejak awal.

## 6. Alur Pengerjaan Per Task

1 task = 1 commit (satu tujuan): domain dulu (+ unit test) → application → interfaces → test parity baru → validasi wajib (`cargo test && cargo clippy -D warnings && cargo build --release` + `node Tester/test_ferox_parity.mjs`) → bump versi per fase → digest.

Urutan Fase 1: **1a → 1b → 1c → 1d** (mode → queue → worktree → delegate), karena 1a & 1b fondasi untuk 1c & 1d.

## 7. Tindak Lanjut Terbuka

- [x] Tunggu & proses hasil audit bug-hunt subagent → tuntaskan P0/P1 (Fase 0)
- [x] Update `ferox_architecture_ddd.md` ke penamaan Rust
- [x] Review & approve roadmap P03 oleh user (full T3-style, Fase 1–3)
- [ ] Mulai task 1a (Permission Modes) setelah Fase 0 beres

---

## 8. PENUTUP FASE 0 (update 2026-12-07, lanjutan sesi)

Audit bug-hunt subagent selesai: **4×P1 + 8×P2**, semua dituntaskan di branch `dev`
(protected: no force-push/deletion; repo personal tanpa collaborator lain = efektif hanya-owner).

| Slice | Commit | Bug |
|---|---|---|
| 1 | `4e5ed08` | 🔴 #1 `&` tunggal bypass allow-rule; 🔴 #2 `$(...)`/backtick bypass; 🟡 #3 heuristic (`rm --recursive`, `git push -f`, `wget\|sh`, `find -delete`) |
| 2 | `ab21759` | 🔴 #4 timeout TTFB 120s (retryable) + body error-path 30s + `/models` 30s |
| 3 | `7fa20c8` | 🔴 #8 write_file baru di luar cwd wajib confirm (anti symlink-escape, fallback leksikal macOS) |
| 4 | `955c5c4` | 🟡 #5 tool_call delta index (id-match + name-fragment); 🟡 #7 SUBAGENT_MAX_ROUNDS=40 |
| 5 | `4d4fc0e` | 🟡 #10 flush confirm yatim saat cancel; 🟡 #11 tmp dir PolicyOnly; 🟡 #12 write_atomic (temp+rename, symlink dotfiles aman) |
| 6 | `25d1ea8` | 🟡 #6 SharedCheckpoints `Arc<Mutex<dyn CheckpointPort>>` — BG worker ikut ter-checkpoint |
| 6 | `7cf105a` | 🟡 #9 4 situs dispatch slash tidak lagi di-drop Esc; toast penjelasan saat slash-busy |

Hasil validasi akhir Fase 0: `cargo test` 9/9 · clippy `-D warnings` 0 · `test_ferox_parity.mjs`
PASS (56 file .rs, 0 DDD violation). Tidak ada `cargo build --release` → binary global tetap v0.2.8.
Dokumen arsitektur (`4_Resources/ferox_architecture_ddd.md`) ditulis ulang ke realitas Rust.

Follow-up tercatat: mock SSE server untuk test parser streaming (#5) — ditunda agar tidak
over-engineering; realitas akan tercakup test parity Fase 3 (server).
