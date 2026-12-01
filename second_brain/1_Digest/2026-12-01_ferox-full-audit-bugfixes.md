# Digest Sesi — Full Audit & Bugfixes (`ferox` v0.2.7)

Tanggal: `2026-12-01`  
Status: **Terpasang secara lokal** di `/opt/homebrew/bin/ferox` & `/opt/homebrew/bin/ferox-tui` (`symlink` ke `/Applications/MAMP/htdocs/IDE/Proyek/ferox/target/release/ferox`). Belum di-commit maupun di-push ke git remote.

## Ringkasan Perbaikan per Lapisan (Clean Architecture + DDD)

### 1. Domain (`Proyek/ferox/src/domain/`)
- `policy/security.rs`:
  - Memperbaiki *wildcard shadowing* pada `matches_command_pattern` (`*sudo*`, `**`) dengan *inline whitespace collapsing* dan regex multiline `(?s)`.
  - Memperketat `evaluate_bash_permission` agar aturan `allow` berskop perintah tidak otomatis meloloskan rantai perintah berbahaya (`cargo test && rm -rf /`).
  - Memperketat `check_sandbox_policy` untuk mendeteksi `${HOME}`, traversal path, dan variasi path/kutipan `sudo`.
  - Memperketat `is_private_host` & `validate_url` terhadap `localhost.`, `[fe81::1]`..`[febf::1]`, NAT64 `64:ff9b::`, alamat multicast/broadcast, serta representasi IPv4 oktal/heksadesimal/shorthand (`0177.0.0.1`, `127.1`).
- `conversation/message.rs`: Menambahkan `rollback_turn_to`, memperbaiki batas minimal pada `rollback_failed_turn` saat indeks 0 bukan `system`, serta memperbarui `is_tool_error_output` agar mendeteksi `exit ?`, `BLOCKED `, `SANDBOX BLOCKED:`, dan `unknown tool:`.
- `policy/glob.rs`: Menormalkan `\\` ke `/` dan menghapus awalan `./` berulang.
- `policy/html.rs`: Menghapus komentar dan blok `<script|style|noscript|svg>` sebelum ekstraksi `<title>` / `<head>`, serta melonggarkan atribut dan tanda kutip pada `parse_duckduckgo_html`.
- `skill.rs`: Menangani frontmatter kosong (`---\n---\n`), penutup `---` di batas baris/EOF, dan pelepasan tanda kutip seimbang pada `parse_frontmatter`.
- `conversation/usage.rs`: Mengurangi *false positive* pencocokan `"o3"`/`"o4"` pada `estimate_context_window` dan menandai campuran model tanpa harga diketahui (`has_unpriced`).

### 2. Application (`Proyek/ferox/src/application/`)
- `build_system_prompt.rs` & `subagent.rs`: Menambahkan `build_system_with_options(..., include_subagent_rule)` sehingga subagent tidak mendapat instruksi memanggil tool `subagent`, menangani `role: ""` agar kembali ke `default_role`, dan menormalisasi `action` di `is_parallel_subagent_args`.
- `tool_registry.rs`: Memberi prefiks `ERROR: ` konsisten pada penolakan `PermissionDecision::Deny` dan `unknown tool:`.
- `agent_session.rs`: Menambahkan `deactivate_skill()`, memangkas skill yang tidak tersedia saat `change_dir()`, mengosongkan `active_skills` & `steer_queue` pada `reset()` dan `resume()`, serta memulihkan `cwd` + `permissions` pada `resume()`.
- `compact_history.rs`: Melindungi `keep_turns == 0`, mengizinkan mid-turn compaction pada pembengkakan parallel tool, dan mencegah penumpukan rekursif `"Tugas asli:"`.
- `run_turn.rs`: Menjalankan pre-turn auto-compact sebelum `cp.begin_turn` dan push `user_text`, memakai `rollback_turn_to` saat error, memvalidasi ID `action="stop"`, dan menjaga `worker` `background: true` di REPL/Headless.
- `slash_commands.rs`: Memperbaiki `/skills off <name>` (`deactivate_skill`), pesan tidak ditemukan pada `/skills show`, argumen kosong `/skills use`, validasi flag `/skills add|remove`, validasi argumen `/update` & `/diff`, serta dukungan `/subagent` & whitespace parsing `/subagents`.

### 3. Infrastructure (`Proyek/ferox/src/infrastructure/`)
- `llm/openai_client.rs`: Timeout respons 180s & SSE idle timeout 90s + batas buffer, pengamanan `tool_calls[].index > 128` dan `index` hilang pada chunk argumen lanjutan, menjaga `tc.id` non-kosong, akumulasi `data:` multi-baris SSE, serta fallback JSON biasa pada HTTP 200 non-SSE.
- `tools/os_sandbox.rs`: Menghentikan kebuntuan/hang saat `max_bytes` terlampaui via `SIGKILL` grup proses + penjaga `reaped` terhadap PGID kedaluwarsa, direktori temp sandbox privat `0o700` yang dibersihkan setelah eksekusi, buffering batas UTF-8, channel bounded (`64`), dan masking direktori sensitif di Seatbelt/`bwrap`.
- `tools/web_client.rs`: Menghapus `.expect(...)` pembuatan klien HTTP dan menyematkan hasil resolusi DNS IP publik (`resolve_to_addrs`) per hop redirect di `safe_fetch`.
- `tools/fs_tools.rs`: Mengabaikan `vendor`/`.venv`/`__pycache__` dengan `.require_git(false)`, menolak file non-reguler pada `read_file`, mewajibkan konfirmasi timpa untuk file biner pada `write_file`, memperbaiki penghapusan baris & pelestarian `\r\n` pada `apply_unique_trimmed_edit`, mengurutkan sebelum memotong `list_dir`, dan membatasi ukuran baca `grep` (2MB).
- `mcp/stdio_mcp_manager.rs`, `updater/github_updater.rs`, `persistence/file_checkpoint_repo.rs`, `config/{file_config_store,providers}.rs`, `skills/{project_context,skills_sh_registry}.rs`:
  - Sanitasi env MCP, drain `stderr`, `kill_on_drop(true)`, pembacaan JSON-RPC tahan frame request server & timeout write+recv.
  - Verifikasi `SHA256SUMS.txt` default saat update (`FEROX_ALLOW_UNVERIFIED_UPDATE=1` opt-out), normalisasi key path checkpoint, izin `0o600` pada `config.json`, penolakan aturan `allow` berisiko dari `.ferox/permissions.json`, serta pemutusan pewarisan `OPENAI_API_KEY` ke endpoint `custom`.

### 4. Interfaces & Pengujian (`Proyek/ferox/src/interfaces/` & `tests/`)
- `cli/container.rs`, `cli/entry.rs`, `cli/setup.rs`, `repl.rs`, `tui/ui.rs`, `tui/app.rs`:
  - Isolasi kredensial/model saat memakai `--base-url` tanpa `--provider`, pengabaian `FEROX_PROVIDER=""`, sanitasi newline paste di wizard setup & filter picker, pencegahan penyimpanan model typo di REPL & TUI.
  - Di `tui/app.rs`: penambahan `dispatch_queued_or_launch`, checkpoint `rollback_turn_to` + `cp.commit_turn()` + pemangkasan blok TUI saat `Esc`, isolasi perintah slash agar tidak masuk `active_steer`, `confirm_queue` yang ter-drain penuh, pembaruan `cwd`/`permissions`/BG state setelah `PickerKind::Resume`/`Undo`, pembatasan scroll chat & penguncian mouse di balik overlay `subagent_monitor`, serta shutdown bersih untuk `bg_spawner_impl` dan `active_task` sebelum `session.save(true)`/`close()`.
- `tests/parity_tests.rs`: Penambahan `audit_domain_and_application_regressions` dan `audit_infrastructure_and_cli_regressions`.

## Hasil Validasi Terakhir
- `cargo test --all-targets`: **9 passed; 0 failed** (`tests/parity_tests.rs` dalam `0.83s`)
- `cargo clippy --all-targets -- -D warnings`: **0 error, 0 warning**
- `cargo build --release --locked`: **selesai sukses (`53.95s`)**
- `node Tester/test_ferox_parity.mjs`: **PASS** (`56 .rs files audited, 0 DDD violations, zero hardcode + setup/reset + 429 retry + config persist + PTY /, @file, paste, pickers, Esc verified`)
- `/opt/homebrew/bin/ferox --version`: **`ferox 0.2.7`**
