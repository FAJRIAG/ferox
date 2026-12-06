//! Application Use Case — dispatcher slash command tunggal untuk REPL & TUI.

use crate::application::agent_session::AgentSession;
use crate::domain::conversation::session::{format_sessions, SessionSummary};
use crate::domain::conversation::usage::format_token_count;
use crate::domain::policy::security::PermissionMode;
use crate::domain::ports::{CheckpointSummary, RemoteSkillEntry};
use crate::domain::schedule::{ScheduleSpec, ScheduleTask};
use crate::domain::skill::SkillInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Repl,
    Tui,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub enum SlashAction {
    NotHandled,
    Exit,
    Model { arg: String },
    ResumePrompt { sessions: Vec<SessionSummary>, output: String },
    UndoPrompt { checkpoints: Vec<CheckpointSummary>, output: String },
    SkillsPrompt { skills: Vec<SkillInfo>, output: String },
    SkillSearchPrompt {
        query: String,
        results: Vec<RemoteSkillEntry>,
        output: String,
    },
    SubagentsPrompt,
    SubagentsStop,
    Copy { text: String },
    ToggleMouseCapture,
    ResetAll,
    SandboxChanged { output: String },
    /// Jalankan teks antrean sebagai turn baru (dari `/queue run`).
    RunPrompt {
        text: String,
        output: String,
        tone: Tone,
    },
    Cleared { output: String },
    HistoryReplaced { output: String, tone: Tone },
    Message { output: String, tone: Tone },
}

#[derive(Debug, Clone, Copy)]
pub struct SlashCommandSpec {
    pub name: &'static str,
    pub args: &'static str,
    pub description: &'static str,
    pub category: &'static str,
    pub takes_arg: bool,
}

pub const SLASH_COMMANDS: &[SlashCommandSpec] = &[
    SlashCommandSpec {
        name: "/help",
        args: "",
        description: "Tampilkan semua perintah & shortcut",
        category: "Umum",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/model",
        args: "[f|id]",
        description: "Pilih / ganti model LLM (picker interaktif)",
        category: "Model",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/skills",
        args: "[find|add|rm]",
        description: "Lihat skill, cari & install dari skills.sh",
        category: "Tools",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/subagents",
        args: "[stop]",
        description: "Pantau log subagent (Ctrl+O) atau `/subagents stop` hentikan",
        category: "Tools",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/mcp",
        args: "[reload]",
        description: "Status server MCP & daftar tool eksternal",
        category: "Tools",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/sandbox",
        args: "[on|off]",
        description: "Status / toggle sandbox OS untuk run_bash",
        category: "Tools",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/mode",
        args: "[supervised|auto-edit|auto]",
        description: "Mode izin: supervised / auto-edit / full access",
        category: "Tools",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/queue",
        args: "[add|run|remove|move|clear]",
        description: "Antrean durable: lihat, tambah, jalankan, ubah urutan",
        category: "Sesi",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/worktree",
        args: "[new|list|remove|prune]",
        description: "Isolasi kerja di git worktree terpisah per sesi",
        category: "Tools",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/fork",
        args: "[no-turn]",
        description: "Cabangkan sesi dari turn tertentu (asli tetap tersimpan)",
        category: "Sesi",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/schedule",
        args: "[add|run|remove]",
        description: "Tugas terjadwal: add \"HH:MM|every Nm\" <prompt>",
        category: "Tools",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/sessions",
        args: "",
        description: "Daftar sesi percakapan tersimpan",
        category: "Sesi",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/resume",
        args: "[no|id]",
        description: "Lanjutkan sesi percakapan sebelumnya",
        category: "Sesi",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/checkpoints",
        args: "",
        description: "Daftar checkpoint file yang bisa di-undo",
        category: "Sesi",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/undo",
        args: "[no]",
        description: "Pulihkan file & percakapan ke sebelum checkpoint",
        category: "Sesi",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/stats",
        args: "",
        description: "Statistik token & estimasi biaya sesi",
        category: "Konteks",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/cost",
        args: "",
        description: "Alias /stats (biaya & pemakaian token)",
        category: "Konteks",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/compact",
        args: "[fokus]",
        description: "Padatkan riwayat lama menjadi ringkasan",
        category: "Konteks",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/diff",
        args: "[staged]",
        description: "Lihat git status & diff perubahan workspace",
        category: "Git",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/copy",
        args: "",
        description: "Salin jawaban asisten terakhir ke clipboard",
        category: "Umum",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/mouse",
        args: "",
        description: "Toggle seleksi teks terminal native vs scroll mouse (Alt+M)",
        category: "Umum",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/cd",
        args: "[path]",
        description: "Lihat / pindah direktori workspace aktif",
        category: "Umum",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/config",
        args: "",
        description: "Tampilkan preferensi & aturan izin tersimpan",
        category: "Umum",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/clear",
        args: "",
        description: "Reset riwayat percakapan (mulai sesi baru)",
        category: "Sesi",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/update",
        args: "[check]",
        description: "Cek & perbarui ferox otomatis ke versi terbaru",
        category: "Umum",
        takes_arg: true,
    },
    SlashCommandSpec {
        name: "/reset",
        args: "",
        description: "Reset total config, sesi, checkpoint & riwayat",
        category: "Umum",
        takes_arg: false,
    },
    SlashCommandSpec {
        name: "/quit",
        args: "",
        description: "Keluar dari ferox (/exit, /q)",
        category: "Umum",
        takes_arg: false,
    },
];

/// Menyaring daftar slash command untuk autocomplete popup saat input diawali `/`.
/// Mengembalikan kosong jika input tidak diawali `/` atau sudah mengandung spasi (argumen).
pub fn filter_slash_commands(input: &str) -> Vec<&'static SlashCommandSpec> {
    if !input.starts_with('/') || input.contains(' ') {
        return Vec::new();
    }
    let needle = input.trim_start_matches('/').to_lowercase();
    if needle.is_empty() {
        return SLASH_COMMANDS.iter().collect();
    }
    let mut prefix: Vec<&'static SlashCommandSpec> = Vec::new();
    let mut contains: Vec<&'static SlashCommandSpec> = Vec::new();
    for spec in SLASH_COMMANDS {
        let cmd = spec.name.trim_start_matches('/');
        if cmd.starts_with(&needle) {
            prefix.push(spec);
        } else if cmd.contains(&needle) || spec.description.to_lowercase().contains(&needle) {
            contains.push(spec);
        }
    }
    prefix.extend(contains);
    prefix
}

pub fn is_known_slash_command(cmd_token: &str) -> bool {
    matches!(cmd_token, "/exit" | "/q" | "/subagent")
        || SLASH_COMMANDS.iter().any(|s| s.name == cmd_token)
}

pub fn format_help(surface: Surface) -> String {
    let common = [
        "/help             tampilkan bantuan ini",
        "/model [f|id]     daftar/pilih/ganti model",
        "/skills [find|add|rm] daftar skill / cari & install dari skills.sh",
        "/subagents [stop] pantau log live subagent (`Ctrl+O`) atau hentikan background",
        "/mcp [reload]     status server MCP & daftar tool eksternal",
        "/sandbox [on|off] status/toggle sandbox run_bash",
        "/mode [m]         mode izin: supervised / auto-edit / auto (full access)",
        "/queue [aksi]    antrean durable: add/run/remove/move/clear",
        "/worktree [aksi]  isolasi kerja: new/list/remove/prune (git)",
        "/fork [no-turn]   cabangkan sesi dari turn tertentu",
        "/schedule [aksi]  tugas terjadwal: add \"HH:MM|every Nm\" <prompt>",
        "/sessions         daftar sesi tersimpan",
        "/resume [no|id]   lanjutkan sesi sebelumnya",
        "/checkpoints      daftar checkpoint file yang bisa di-undo",
        "/undo [no]        kembalikan file & percakapan ke sebelum checkpoint",
        "/stats (/cost)    statistik token & estimasi biaya sesi",
        "/compact [fokus]  padatkan riwayat percakapan lama menjadi ringkasan",
        "/diff [staged]    lihat git status & diff perubahan workspace",
        "/copy             salin jawaban asisten terakhir ke clipboard",
        "/mouse            toggle seleksi terminal native vs scroll mouse (Alt+M)",
        "/cd [path]        lihat atau pindah direktori workspace aktif",
        "/config           tampilkan preferensi & aturan izin tersimpan",
        "/clear            reset riwayat percakapan (mulai sesi baru)",
        "/update [check]   cek rilis baru atau perbarui binary ferox otomatis",
        "/reset            reset total semua config, sesi, checkpoint & riwayat",
        "/quit (/exit, /q) keluar (atau Ctrl+C / Ctrl+D)",
    ];
    match surface {
        Surface::Tui => {
            let mut lines: Vec<String> = common.iter().map(|s| s.to_string()).collect();
            lines.push("@<file>           autocomplete & sisipkan path file".to_string());
            lines.push("shift+enter       baris baru (multi-line input & paste)".to_string());
            lines.push("drag mouse / alt+m blok kata-kata untuk auto-copy / mode seleksi terminal".to_string());
            lines.push("ctrl+o / ctrl+v   pantau log subagent live / tempel clipboard OS".to_string());
            lines.push("enter saat sibuk  antre & sisipkan prompt baru sambil agent berjalan".to_string());
            lines.push("↑ / ↓             riwayat prompt sebelumnya".to_string());
            lines.push("shift+tab         ganti mode auto/confirm".to_string());
            lines.push("pgup/pgdn / wheel scroll riwayat percakapan".to_string());
            lines.push("esc               hentikan proses / tutup popup".to_string());
            lines.push("ctrl+c / ctrl+d   keluar kapan saja".to_string());
            lines.join("\n")
        }
        Surface::Repl => {
            let mut lines = vec!["perintah:".to_string()];
            lines.extend(common.iter().map(|l| format!("  {l}")));
            lines.push("tools: read_file, write_file, edit_file, list_dir, glob, grep, run_bash, skill, web_fetch, web_search, subagent".to_string());
            lines.push("project context: AGENTS.md / CLAUDE.md / GEMINI.md di cwd dimuat otomatis".to_string());
            lines.push("skills: skills/<nama>/SKILL.md (proyek) atau ~/.config/ferox/skills/ (global)".to_string());
            lines.join("\n")
        }
    }
}

pub async fn dispatch_slash_command(
    session: &mut AgentSession,
    raw_input: &str,
    surface: Surface,
) -> SlashAction {
    let text = raw_input.trim();
    if !text.starts_with('/') {
        return SlashAction::NotHandled;
    }

    if matches!(text, "/exit" | "/quit" | "/q") {
        return SlashAction::Exit;
    }

    if text == "/help" {
        return SlashAction::Message {
            output: format_help(surface),
            tone: Tone::Info,
        };
    }

    let mut ws = text.split_whitespace();
    if let Some("/subagents" | "/subagent") = ws.next() {
        return match (ws.next(), ws.next()) {
            (None, _) => match surface {
                Surface::Tui => SlashAction::SubagentsPrompt,
                Surface::Repl => SlashAction::Message {
                    output: "Gunakan Ctrl+O atau `/subagents` di mode TUI interaktif untuk membuka panel monitor log subagent.".to_string(),
                    tone: Tone::Info,
                },
            },
            (Some("stop"), None) => match surface {
                Surface::Tui => SlashAction::SubagentsStop,
                Surface::Repl => SlashAction::Message {
                    output: "Di REPL subagent berjalan sinkron; tekan Ctrl+C atau Esc di TUI untuk menghentikan.".to_string(),
                    tone: Tone::Info,
                },
            },
            _ => SlashAction::Message {
                output: "gunakan: `/subagents` atau `/subagents stop`".to_string(),
                tone: Tone::Warn,
            },
        };
    }

    if text == "/mouse" {
        return match surface {
            Surface::Tui => SlashAction::ToggleMouseCapture,
            Surface::Repl => SlashAction::Message {
                output: "/mouse hanya berlaku di TUI interaktif (di REPL seleksi terminal sudah aktif secara default)".to_string(),
                tone: Tone::Info,
            },
        };
    }

    if text == "/cd" || text.starts_with("/cd ") {
        let arg = text["/cd".len()..].trim();
        if arg.is_empty() {
            return SlashAction::Message {
                output: format!("workspace aktif: {}", session.cwd.display()),
                tone: Tone::Info,
            };
        }
        return match session.ports.fs_tools.resolve_dir(&session.cwd, arg) {
            Ok(dir) => {
                session.change_dir(dir.clone());
                let skill_cnt = session.ports.skills.discover(&session.cwd).len();
                SlashAction::Message {
                    output: format!(
                        "workspace pindah ke: {}\nsystem prompt, AGENTS.md & {skill_cnt} skills dimuat ulang.",
                        dir.display()
                    ),
                    tone: Tone::Success,
                }
            }
            Err(e) => SlashAction::Message {
                output: format!("gagal pindah direktori: {e}"),
                tone: Tone::Error,
            },
        };
    }

    if text == "/update" || text.starts_with("/update ") {
        let arg = text["/update".len()..].trim();
        if arg == "check" {
            return match session.ports.updater.check_update(true).await {
                Ok(Some(info)) => SlashAction::Message {
                    output: format!(
                        "⬆ Update tersedia: ferox v{} → v{}\nJalankan `/update` (atau `ferox --update`) untuk memperbarui otomatis.\nRilis: {}",
                        info.current_version, info.latest_version, info.release_url
                    ),
                    tone: Tone::Warn,
                },
                Ok(None) => SlashAction::Message {
                    output: format!("ferox v{} sudah versi paling baru ✓", env!("CARGO_PKG_VERSION")),
                    tone: Tone::Success,
                },
                Err(e) => SlashAction::Message {
                    output: format!("gagal memeriksa update: {e}"),
                    tone: Tone::Error,
                },
            };
        }
        if !arg.is_empty() {
            return SlashAction::Message {
                output: "gunakan: `/update` atau `/update check`".to_string(),
                tone: Tone::Warn,
            };
        }
        return match session.ports.updater.self_update().await {
            Ok(outcome) => SlashAction::Message {
                output: outcome.message,
                tone: if outcome.updated { Tone::Success } else { Tone::Info },
            },
            Err(e) => SlashAction::Message {
                output: format!("gagal memperbarui ferox: {e}"),
                tone: Tone::Error,
            },
        };
    }

    if text == "/model" || text.starts_with("/model ") {
        let arg = text["/model".len()..].trim().to_string();
        return SlashAction::Model { arg };
    }

    if text == "/skills" || text.starts_with("/skills ") {
        let arg = text["/skills".len()..].trim();
        let parts: Vec<&str> = arg.split_whitespace().collect();

        // Subcommand `find` / `search` → cari live di https://skills.sh/
        if let Some(&sub) = parts.first() {
            if matches!(sub, "find" | "search") {
                let query = parts[1..].join(" ");
                if query.is_empty() {
                    return SlashAction::Message {
                        output: "gunakan: /skills find <kata-kunci>  (contoh: /skills find react)"
                            .to_string(),
                        tone: Tone::Warn,
                    };
                }
                return match session.ports.skill_registry.search(&query, 25).await {
                    Ok(results) if results.is_empty() => SlashAction::Message {
                        output: format!("tidak ada skill cocok di skills.sh untuk \"{query}\""),
                        tone: Tone::Info,
                    },
                    Ok(results) => {
                        let list = results
                            .iter()
                            .enumerate()
                            .map(|(i, r)| {
                                format!(
                                    "{:>2}. {} ({} · {} installs)\n    /skills add {}",
                                    i + 1,
                                    r.name,
                                    r.source,
                                    format_token_count(r.installs),
                                    r.id
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        let output = format!("Hasil pencarian skills.sh untuk \"{query}\":\n{list}");
                        if surface == Surface::Tui {
                            SlashAction::SkillSearchPrompt {
                                query,
                                results,
                                output,
                            }
                        } else {
                            SlashAction::Message {
                                output,
                                tone: Tone::Info,
                            }
                        }
                    }
                    Err(e) => SlashAction::Message {
                        output: format!("gagal mencari di skills.sh: {e}"),
                        tone: Tone::Error,
                    },
                };
            }

            // Subcommand `add` / `install` → install skill langsung dari skills.sh / GitHub
            if matches!(sub, "add" | "install") {
                let mut global = false;
                let mut unknown_flag: Option<&str> = None;
                let mut positional: Vec<&str> = Vec::new();
                for p in &parts[1..] {
                    if matches!(*p, "-g" | "--global") {
                        global = true;
                    } else if p.starts_with('-') {
                        unknown_flag = Some(*p);
                    } else {
                        positional.push(*p);
                    }
                }
                if let Some(bad) = unknown_flag {
                    return SlashAction::Message {
                        output: format!("opsi tidak dikenal `{bad}` — gunakan: /skills add <owner/repo[/skill]> [-g]"),
                        tone: Tone::Warn,
                    };
                }
                let spec = positional.first().copied().unwrap_or("");
                if spec.is_empty() || positional.len() > 1 {
                    return SlashAction::Message {
                        output: "gunakan: /skills add <owner/repo[/skill]> [-g]  (contoh: /skills add vercel-labs/agent-skills)".to_string(),
                        tone: Tone::Warn,
                    };
                }
                return match session
                    .ports
                    .skill_registry
                    .install(spec, &session.cwd, global)
                    .await
                {
                    Ok(out) => {
                        for s in &out.installed {
                            session.activate_skill(s);
                        }
                        session.refresh_system_prompt();
                        let scope = if global { "global" } else { "proyek" };
                        SlashAction::Message {
                            output: format!(
                                "✓ {} skill terpasang & langsung AKTIF ({scope} → {}):\n  - ★ {}\nKetik instruksimu sekarang — agent otomatis menjalankan skill ini.",
                                out.installed.len(),
                                out.target_dir,
                                out.installed.join("\n  - ★ ")
                            ),
                            tone: Tone::Success,
                        }
                    }
                    Err(e) => SlashAction::Message {
                        output: format!("gagal menginstall skill \"{spec}\": {e}"),
                        tone: Tone::Error,
                    },
                };
            }

            // Subcommand `remove` / `rm` / `uninstall`
            if matches!(sub, "remove" | "rm" | "uninstall") {
                let mut global = false;
                let mut unknown_flag: Option<&str> = None;
                let mut positional: Vec<&str> = Vec::new();
                for p in &parts[1..] {
                    if matches!(*p, "-g" | "--global") {
                        global = true;
                    } else if p.starts_with('-') {
                        unknown_flag = Some(*p);
                    } else {
                        positional.push(*p);
                    }
                }
                if let Some(bad) = unknown_flag {
                    return SlashAction::Message {
                        output: format!("opsi tidak dikenal `{bad}` — gunakan: /skills remove <nama-skill> [-g]"),
                        tone: Tone::Warn,
                    };
                }
                let target = positional.first().copied().unwrap_or("");
                if target.is_empty() || positional.len() > 1 {
                    return SlashAction::Message {
                        output: "gunakan: /skills remove <nama-skill> [-g]".to_string(),
                        tone: Tone::Warn,
                    };
                }
                return match session
                    .ports
                    .skill_registry
                    .remove(target, &session.cwd, global)
                {
                    Ok(true) => {
                        session.active_skills.retain(|s| s != target);
                        session.refresh_system_prompt();
                        SlashAction::Message {
                            output: format!("✓ skill \"{target}\" dihapus"),
                            tone: Tone::Success,
                        }
                    }
                    Ok(false) => SlashAction::Message {
                        output: format!(
                            "skill \"{target}\" tidak ditemukan di direktori lokal (catatan: skill built-in tidak bisa dihapus)"
                        ),
                        tone: Tone::Warn,
                    },
                    Err(e) => SlashAction::Message {
                        output: format!("gagal menghapus skill \"{target}\": {e}"),
                        tone: Tone::Error,
                    },
                };
            }

            // Subcommand `off` / `clear` → nonaktifkan skill aktif di sesi berjalan
            if matches!(sub, "off" | "clear") {
                if parts.len() >= 2 {
                    let target = parts[1];
                    if session.deactivate_skill(target) {
                        return SlashAction::Message {
                            output: format!("○ skill \"{target}\" dinonaktifkan dari sesi ini"),
                            tone: Tone::Info,
                        };
                    }
                    return SlashAction::Message {
                        output: format!("skill \"{target}\" memang belum aktif"),
                        tone: Tone::Warn,
                    };
                }
                let cleared = session.clear_active_skills();
                return SlashAction::Message {
                    output: if cleared > 0 {
                        format!("○ {cleared} skill aktif dinonaktifkan dari sesi ini")
                    } else {
                        "belum ada skill yang sedang diaktifkan".to_string()
                    },
                    tone: Tone::Info,
                };
            }

            // Subcommand `show` / `view` → tampilkan isi lengkap SKILL.md
            if matches!(sub, "show" | "view") {
                let target = parts[1..].join(" ");
                if target.is_empty() {
                    return SlashAction::Message {
                        output: "gunakan: /skills show <nama-skill>".to_string(),
                        tone: Tone::Warn,
                    };
                }
                if let Some(body) = session.ports.skills.load(&session.cwd, &target) {
                    return SlashAction::Message {
                        output: format!("# Skill: {target}\n\n{}", body.trim()),
                        tone: Tone::Info,
                    };
                }
                return SlashAction::Message {
                    output: format!("skill \"{target}\" tidak ditemukan secara lokal (lihat `/skills` atau cari via `/skills find {target}`)."),
                    tone: Tone::Warn,
                };
            }

            if sub == "use" {
                let target = parts[1..].join(" ");
                if target.is_empty() {
                    return SlashAction::Message {
                        output: "gunakan: /skills use <nama-skill> (atau `/skills <nama-skill>`)".to_string(),
                        tone: Tone::Warn,
                    };
                }
            }
        }

        let skills = session.ports.skills.discover(&session.cwd);
        if arg.is_empty() {
            if skills.is_empty() {
                return SlashAction::Message {
                    output: "belum ada skill — cari di skills.sh lewat `/skills find <kata>`".to_string(),
                    tone: Tone::Info,
                };
            }
            let list_text = skills
                .iter()
                .map(|s| {
                    let active_mark = if session.is_skill_active(&s.name) {
                        " [★ AKTIF]"
                    } else {
                        ""
                    };
                    format!("{}{active_mark} — {}\n  {}", s.name, s.description, s.source)
                })
                .collect::<Vec<_>>()
                .join("\n\n")
                + "\n\naktifkan: /skills <nama> | baca isi: /skills show <nama> | nonaktifkan: /skills off | cari online: /skills find <kata>";
            if surface == Surface::Tui {
                return SlashAction::SkillsPrompt {
                    skills,
                    output: list_text,
                };
            }
            return SlashAction::Message {
                output: list_text,
                tone: Tone::Info,
            };
        }

        let target = arg.strip_prefix("use ").map(str::trim).unwrap_or(arg);
        if session.activate_skill(target) {
            return SlashAction::Message {
                output: format!(
                    "★ Skill \"{target}\" AKTIF untuk sesi ini!\nKetik instruksimu sekarang — agent otomatis menjalankan playbook `{target}`.\n(Baca isi: `/skills show {target}` · Nonaktifkan: `/skills off {target}`)"
                ),
                tone: Tone::Success,
            };
        }

        // Jika tidak ada secara lokal, langsung cari otomatis di skills.sh!
        if let Ok(results) = session.ports.skill_registry.search(target, 25).await {
            if !results.is_empty() {
                let list = results
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        format!(
                            "{:>2}. {} ({} · {} installs)\n    /skills add {}",
                            i + 1,
                            r.name,
                            r.source,
                            format_token_count(r.installs),
                            r.id
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let output = format!(
                    "Skill \"{target}\" belum terpasang lokal — ditemukan di skills.sh:\n{list}"
                );
                if surface == Surface::Tui {
                    return SlashAction::SkillSearchPrompt {
                        query: target.to_string(),
                        results,
                        output,
                    };
                }
                return SlashAction::Message {
                    output,
                    tone: Tone::Info,
                };
            }
        }

        let avail = if skills.is_empty() {
            "tidak ada".to_string()
        } else {
            skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
        };
        return SlashAction::Message {
            output: format!("skill \"{target}\" tidak ditemukan lokal maupun di skills.sh (lokal: {avail})"),
            tone: Tone::Error,
        };
    }

    if text == "/mcp" || text.starts_with("/mcp ") {
        let arg = text["/mcp".len()..].trim();
        if let Some(mcp) = session.mcp.as_mut() {
            if arg == "reload" {
                mcp.reload().await;
            }
            let status = mcp.format_status();
            let output = if arg == "reload" {
                format!("MCP dimuat ulang\n{status}")
            } else {
                status
            };
            return SlashAction::Message {
                output,
                tone: if arg == "reload" { Tone::Success } else { Tone::Info },
            };
        }
        return SlashAction::Message {
            output: "MCP tidak aktif".to_string(),
            tone: Tone::Info,
        };
    }

    if text == "/sandbox" || text.starts_with("/sandbox ") {
        let arg = text["/sandbox".len()..].trim().to_lowercase();
        match arg.as_str() {
            "" => {}
            "on" | "1" | "true" => {
                session.sandbox = true;
                session.persist_sandbox(true);
            }
            "off" | "0" | "false" => {
                session.sandbox = false;
                session.persist_sandbox(false);
            }
            _ => {
                return SlashAction::Message {
                    output: format!("argumen tidak dikenal \"{arg}\" — gunakan: /sandbox on | /sandbox off"),
                    tone: Tone::Warn,
                };
            }
        }
        return SlashAction::SandboxChanged {
            output: session.ports.shell.format_sandbox_status(session.sandbox),
        };
    }

    if text == "/mode" || text.starts_with("/mode ") {
        let arg = text["/mode".len()..].trim();
        if arg.is_empty() {
            return SlashAction::Message {
                output: format!(
                    "mode izin saat ini: {}\n{}",
                    session.permission_mode.as_str(),
                    session.permission_mode.label()
                ),
                tone: Tone::Info,
            };
        }
        return match PermissionMode::parse(arg) {
            Some(m) => {
                session.set_mode(m);
                SlashAction::Message {
                    output: format!("✓ mode izin → {} — {}", m.as_str(), m.label()),
                    tone: Tone::Success,
                }
            }
            None => SlashAction::Message {
                output: format!(
                    "mode tidak dikenal \"{arg}\" — gunakan: /mode supervised | /mode auto-edit | /mode auto"
                ),
                tone: Tone::Warn,
            },
        };
    }

    if text == "/queue" || text.starts_with("/queue ") {
        let rest = text["/queue".len()..].trim();
        let (sub, arg) = match rest.split_once(' ') {
            Some((s, a)) => (s.trim().to_lowercase(), a.trim()),
            None => (rest.to_lowercase(), ""),
        };
        return match sub.as_str() {
            "" | "list" => {
                let q = session.queue_snapshot();
                if q.is_empty() {
                    SlashAction::Message {
                        output: "antrean kosong — gunakan `/queue add <teks>` atau kirim prompt saat agent sibuk".to_string(),
                        tone: Tone::Info,
                    }
                } else {
                    let body = q
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            let one = t.split_whitespace().collect::<Vec<_>>().join(" ");
                            format!("{:>2}. {}", i + 1, one.chars().take(80).collect::<String>())
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    SlashAction::Message {
                        output: format!("antrean durable ({} pesan, survive restart):\n{body}\n\n`/queue run` jalankan pertama · `/queue remove <no>` · `/queue move <dari> <ke>` · `/queue clear`", q.len()),
                        tone: Tone::Info,
                    }
                }
            }
            "add" => {
                if arg.is_empty() {
                    SlashAction::Message {
                        output: "ERROR: `/queue add <teks>` butuh teks pesan".to_string(),
                        tone: Tone::Warn,
                    }
                } else {
                    session.enqueue(arg);
                    SlashAction::Message {
                        output: format!(
                            "✓ masuk antrean ({}) — `/queue` untuk melihat",
                            session.queued_count()
                        ),
                        tone: Tone::Success,
                    }
                }
            }
            "run" => {
                match session.queue_remove(1) {
                    Some(next) => SlashAction::RunPrompt {
                        text: next,
                        output: format!("▶ menjalankan antrean (sisa {})", session.queued_count()),
                        tone: Tone::Info,
                    },
                    None => SlashAction::Message {
                        output: "antrean kosong".to_string(),
                        tone: Tone::Warn,
                    },
                }
            }
            "remove" | "rm" => {
                let pos = arg.parse::<usize>().ok();
                match pos.and_then(|p| session.queue_remove(p)) {
                    Some(_) => SlashAction::Message {
                        output: format!("✓ dihapus — sisa {} pesan", session.queued_count()),
                        tone: Tone::Success,
                    },
                    None => SlashAction::Message {
                        output: format!("ERROR: nomor antrean tidak valid \"{arg}\""),
                        tone: Tone::Warn,
                    },
                }
            }
            "move" | "mv" => {
                let nums: Vec<usize> = arg.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if nums.len() == 2 && session.queue_move(nums[0], nums[1]) {
                    SlashAction::Message {
                        output: format!("✓ dipindah {} → {}", nums[0], nums[1]),
                        tone: Tone::Success,
                    }
                } else {
                    SlashAction::Message {
                        output: "ERROR: gunakan `/queue move <dari> <ke>` (posisi 1-based valid)".to_string(),
                        tone: Tone::Warn,
                    }
                }
            }
            "clear" => {
                let n = session.queued_count();
                session.queue_clear();
                SlashAction::Message {
                    output: format!("✓ antrean dikosongkan ({} pesan dibuang)", n),
                    tone: Tone::Success,
                }
            }
            other => SlashAction::Message {
                output: format!("sub-perintah tidak dikenal \"{other}\" — gunakan: list | add | run | remove | move | clear"),
                tone: Tone::Warn,
            },
        };
    }

    if text == "/worktree" || text.starts_with("/worktree ") {
        let sub = text["/worktree".len()..].trim();
        let (verb, arg) = match sub.split_once(' ') {
            Some((v, a)) => (v.trim().to_lowercase(), a.trim()),
            None => (if sub.is_empty() { "list".to_string() } else { sub.to_lowercase() }, ""),
        };
        return match verb.as_str() {
            "new" | "create" => match session.worktree_create().await {
                Ok(path) => {
                    let prev = session.cwd.clone();
                    session.change_dir(path.clone());
                    SlashAction::Message {
                        output: format!(
                            "✓ worktree siap: {}\nbranch: ferox/{}\ncwd sesi pindah ke sini (kembali dengan `/cd {}`)",
                            path.display(),
                            session.id,
                            prev.display()
                        ),
                        tone: Tone::Success,
                    }
                }
                Err(e) => SlashAction::Message {
                    output: format!("ERROR: {e}"),
                    tone: Tone::Error,
                },
            },
            "list" | "" => match session.worktree_list().await {
                Ok(list) if list.is_empty() => SlashAction::Message {
                    output: "belum ada worktree — `/worktree new` untuk membuat".to_string(),
                    tone: Tone::Info,
                },
                Ok(list) => {
                    let body = list
                        .iter()
                        .enumerate()
                        .map(|(i, w)| {
                            let cur = if w.path == session.cwd.to_string_lossy() { " ← saat ini" } else { "" };
                            format!(
                                "{:>2}. [{}] {} {}{}",
                                i + 1,
                                if w.branch.is_empty() { w.head.clone() } else { w.branch.clone() },
                                w.head,
                                w.path,
                                cur
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    SlashAction::Message {
                        output: format!("worktree repo ini:\n{body}\n\n`/worktree new` buat baru · `/worktree remove <no>` hapus · `/worktree prune` bersihkan"),
                        tone: Tone::Info,
                    }
                }
                Err(e) => SlashAction::Message {
                    output: format!("ERROR: {e}"),
                    tone: Tone::Error,
                },
            },
            "remove" | "rm" => {
                let pos = arg.parse::<usize>().ok();
                match pos {
                    Some(p) => match session.worktree_remove(p).await {
                        Ok(msg) => SlashAction::Message {
                            output: format!("✓ {msg}"),
                            tone: Tone::Success,
                        },
                        Err(e) => SlashAction::Message {
                            output: format!("ERROR: {e}"),
                            tone: Tone::Error,
                        },
                    },
                    None => SlashAction::Message {
                        output: "ERROR: gunakan `/worktree remove <no>` (nomor dari `/worktree list`)".to_string(),
                        tone: Tone::Warn,
                    },
                }
            }
            "prune" => match session.worktree_prune().await {
                Ok(msg) => SlashAction::Message {
                    output: if msg.trim().is_empty() {
                        "✓ tidak ada referensi worktree basi".to_string()
                    } else {
                        format!("✓ pruned:\n{msg}")
                    },
                    tone: Tone::Success,
                },
                Err(e) => SlashAction::Message {
                    output: format!("ERROR: {e}"),
                    tone: Tone::Error,
                },
            },
            other => SlashAction::Message {
                output: format!("sub-perintah tidak dikenal \"{other}\" — gunakan: new | list | remove | prune"),
                tone: Tone::Warn,
            },
        };
    }

    if text == "/fork" || text.starts_with("/fork ") {
        let arg = text["/fork".len()..].trim();
        let upto = if arg.is_empty() {
            None
        } else {
            match arg.parse::<usize>() {
                Ok(n) => Some(n),
                Err(_) => {
                    return SlashAction::Message {
                        output: "gunakan `/fork` (seluruh riwayat) atau `/fork <no-turn>` (mis. /fork 2)".to_string(),
                        tone: Tone::Warn,
                    };
                }
            }
        };
        return match session.fork(upto) {
            Ok(new_id) => SlashAction::HistoryReplaced {
                output: format!(
                    "✓ fork dibuat: {new_id}\nsesi aktif sekarang fork ini; sesi asli tetap tersimpan (`/sessions`)"
                ),
                tone: Tone::Success,
            },
            Err(e) => SlashAction::Message {
                output: format!("ERROR: {e}"),
                tone: Tone::Error,
            },
        };
    }

    if text == "/schedule" || text.starts_with("/schedule ") {
        let rest = text["/schedule".len()..].trim();
        let (sub, arg) = match rest.split_once(' ') {
            Some((s, a)) => (s.trim().to_lowercase(), a.trim()),
            None => (rest.to_lowercase(), ""),
        };
        let mut tasks = session.ports.config.load_schedules();
        return match sub.as_str() {
            "" | "list" => {
                if tasks.is_empty() {
                    SlashAction::Message {
                        output: "belum ada tugas terjadwal — contoh: /schedule add \"09:00\" review PR\natau interval: /schedule add \"every 30m\" cek CI\n(catatan: eksekusi berjalan selagi ferox terbuka)".to_string(),
                        tone: Tone::Info,
                    }
                } else {
                    tasks.sort_by_key(|t| t.next_run_ms);
                    let body = tasks
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            let state = if t.enabled { "▶" } else { "⏸" };
                            format!(
                                "{:>2}. {} [{}] {}\n     {}",
                                i + 1,
                                state,
                                t.spec.as_str(),
                                t.prompt.chars().take(60).collect::<String>(),
                                if t.enabled {
                                    t.spec.describe_next(t.next_run_ms)
                                } else {
                                    "nonaktif".to_string()
                                }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    SlashAction::Message {
                        output: format!("tugas terjadwal:\n{body}\n\n`/schedule run <no>` jalankan sekarang · `/schedule remove <no>` hapus"),
                        tone: Tone::Info,
                    }
                }
            }
            "add" => {
                // Hormati kutip: /schedule add "every 15m" cek CI — atau tanpa kutip.
                let (spec_raw, prompt) = if let Some(rest) = arg.strip_prefix('"') {
                    match rest.split_once('"') {
                        Some((s, p)) => (s.trim(), p.trim()),
                        None => {
                            return SlashAction::Message {
                                output: "ERROR: kutip tidak tertutup — contoh: /schedule add \"09:00\" review PR".to_string(),
                                tone: Tone::Warn,
                            };
                        }
                    }
                } else {
                    match arg.split_once(' ') {
                        Some((s, p)) => (s.trim(), p.trim()),
                        None => {
                            return SlashAction::Message {
                                output: "ERROR: gunakan `/schedule add \"HH:MM\" <prompt>` atau `/schedule add \"every Nm\" <prompt>`".to_string(),
                                tone: Tone::Warn,
                            };
                        }
                    }
                };
                let Some(spec) = ScheduleSpec::parse(spec_raw) else {
                    return SlashAction::Message {
                        output: format!("spesifikasi jadwal tidak valid \"{spec_raw}\" — contoh: \"09:30\", \"every 15m\", \"every 2h\""),
                        tone: Tone::Warn,
                    };
                };
                let prompt = prompt.trim();
                if prompt.is_empty() {
                    return SlashAction::Message {
                        output: "ERROR: prompt tugas tidak boleh kosong".to_string(),
                        tone: Tone::Warn,
                    };
                }
                let now = chrono::Utc::now().timestamp_millis();
                tasks.push(ScheduleTask {
                    id: format!("sch-{now}"),
                    next_run_ms: spec.next_run_after(now),
                    spec,
                    prompt: prompt.to_string(),
                    last_run_ms: None,
                    enabled: true,
                });
                session.ports.config.save_schedules(&tasks);
                SlashAction::Message {
                    output: format!("✓ tugas terjadwal ditambahkan (total {}) — eksekusi berjalan selagi ferox terbuka", tasks.len()),
                    tone: Tone::Success,
                }
            }
            "run" => {
                let pos = arg.parse::<usize>().ok();
                match pos.filter(|p| *p >= 1 && *p <= tasks.len()) {
                    Some(p) => {
                        let task = tasks[p - 1].clone();
                        SlashAction::RunPrompt {
                            text: task.prompt,
                            output: format!("▶ menjalankan tugas terjadwal [{}]", task.spec.as_str()),
                            tone: Tone::Info,
                        }
                    }
                    None => SlashAction::Message {
                        output: format!("ERROR: nomor tugas tidak valid \"{arg}\" (1-{})", tasks.len()),
                        tone: Tone::Warn,
                    },
                }
            }
            "remove" | "rm" => {
                let pos = arg.parse::<usize>().ok();
                match pos.filter(|p| *p >= 1 && *p <= tasks.len()) {
                    Some(p) => {
                        tasks.remove(p - 1);
                        session.ports.config.save_schedules(&tasks);
                        SlashAction::Message {
                            output: format!("✓ tugas dihapus — sisa {}", tasks.len()),
                            tone: Tone::Success,
                        }
                    }
                    None => SlashAction::Message {
                        output: format!("ERROR: nomor tugas tidak valid \"{arg}\" (1-{})", tasks.len()),
                        tone: Tone::Warn,
                    },
                }
            }
            other => SlashAction::Message {
                output: format!("sub-perintah tidak dikenal \"{other}\" — gunakan: list | add | run | remove"),
                tone: Tone::Warn,
            },
        };
    }

    if text == "/sessions" {
        return SlashAction::Message {
            output: format_sessions(&session.list_sessions(20)),
            tone: Tone::Info,
        };
    }

    if text == "/resume" || text.starts_with("/resume ") {
        let arg = text["/resume".len()..].trim();
        if arg.is_empty() {
            let sessions = session.list_sessions(20);
            let body = format_sessions(&sessions);
            let output = if sessions.is_empty() {
                body
            } else {
                format!("{body}\n\nlanjutkan: /resume <nomor|id>")
            };
            return SlashAction::ResumePrompt { sessions, output };
        }
        let res = session.resume(arg);
        if !res.ok {
            return SlashAction::Message {
                output: res.reason,
                tone: Tone::Error,
            };
        }
        return SlashAction::HistoryReplaced {
            output: format!("sesi dimuat: {} ({} turn)", res.id, res.turns),
            tone: Tone::Success,
        };
    }

    if text == "/checkpoints" {
        let output = session
            .checkpoints
            .as_ref()
            .and_then(|c| c.lock().ok())
            .map(|c| c.format_list(&session.cwd))
            .unwrap_or_else(|| "checkpoint tidak aktif".to_string());
        return SlashAction::Message {
            output,
            tone: Tone::Info,
        };
    }

    if text == "/undo" || text.starts_with("/undo ") {
        let arg = text["/undo".len()..].trim();
        if arg.is_empty() && surface == Surface::Tui {
            let summaries = session.checkpoint_summaries();
            if !summaries.is_empty() {
                let output = session
                    .checkpoints
                    .as_ref()
                    .and_then(|c| c.lock().ok())
                    .map(|c| c.format_list(&session.cwd))
                    .unwrap_or_default();
                return SlashAction::UndoPrompt {
                    checkpoints: summaries,
                    output,
                };
            }
        }
        let ref_opt = if arg.is_empty() { None } else { Some(arg) };
        let res = session.undo(ref_opt);
        if !res.ok {
            return SlashAction::Message {
                output: res.reason,
                tone: Tone::Warn,
            };
        }
        let output = session
            .checkpoints
            .as_ref()
            .and_then(|c| c.lock().ok())
            .map(|c| c.format_undo_result(&res, &session.cwd))
            .unwrap_or_else(|| "undo berhasil".to_string());
        return SlashAction::HistoryReplaced {
            output,
            tone: Tone::Success,
        };
    }

    if text == "/diff" || text.starts_with("/diff ") {
        let arg = text["/diff".len()..].trim();
        let cmd = if arg.is_empty() {
            "git status -sb && echo '---' && git diff --stat && git diff"
        } else if matches!(arg, "staged" | "--staged" | "--cached") {
            "git status -sb && echo '---' && git diff --staged --stat && git diff --staged"
        } else {
            return SlashAction::Message {
                output: "gunakan: `/diff` atau `/diff staged`".to_string(),
                tone: Tone::Warn,
            };
        };
        let out = session
            .ports
            .shell
            .exec_direct(cmd, &session.cwd, 15_000, 128 * 1024, None)
            .await;
        let clipped: String = out.chars().take(8_000).collect();
        return SlashAction::Message {
            output: clipped,
            tone: Tone::Info,
        };
    }

    if text == "/copy" {
        return match session.last_assistant_text() {
            Some(content) => SlashAction::Copy { text: content },
            None => SlashAction::Message {
                output: "belum ada jawaban asisten untuk disalin".to_string(),
                tone: Tone::Warn,
            },
        };
    }

    if text == "/config" {
        let prefs = session.ports.config.load_preferences();
        let perms = &session.permissions;
        let rounds_txt = if session.max_rounds == 0 {
            "unlimited (Esc hentikan · atur via FEROX_MAX_ROUNDS)".to_string()
        } else {
            format!("{} ronde", session.max_rounds)
        };
        let lines = [
            format!("model aktif  : {}", session.client.model()),
            format!("model saved  : {}", prefs.model.as_deref().unwrap_or("(default preset)")),
            format!("sandbox      : {} (saved: {:?})", if session.sandbox { "AKTIF" } else { "MATI" }, prefs.sandbox),
            format!("mode saved   : {}", prefs.mode.as_deref().unwrap_or("auto")),
            format!("max rounds   : {rounds_txt}"),
            format!("auto-compact : >= {}% context window", session.auto_compact_pct),
            format!("perm allow   : {} aturan ({})", perms.allow.len(), if perms.allow.is_empty() { "-".to_string() } else { perms.allow.join(", ") }),
            format!("perm deny    : {} aturan ({})", perms.deny.len(), if perms.deny.is_empty() { "-".to_string() } else { perms.deny.join(", ") }),
            "lokasi file  : ~/.config/ferox/config.json & permissions.json (+ .ferox/permissions.json)".to_string(),
        ];
        return SlashAction::Message {
            output: lines.join("\n"),
            tone: Tone::Info,
        };
    }

    if text == "/stats" || text == "/cost" {
        let model = session.client.model();
        return SlashAction::Message {
            output: session.usage.format_summary(&session.messages, &model),
            tone: Tone::Info,
        };
    }

    if text == "/compact" || text.starts_with("/compact ") {
        let instruction = text["/compact".len()..].trim();
        return match session.compact(instruction).await {
            Ok(res) if !res.compacted => SlashAction::Message {
                output: res.reason,
                tone: Tone::Info,
            },
            Ok(res) => SlashAction::HistoryReplaced {
                output: format!(
                    "konteks dipadatkan: {} → {} pesan (~{} → ~{} tok)",
                    res.before_count,
                    res.after_count,
                    format_token_count(res.before_tokens),
                    format_token_count(res.after_tokens),
                ),
                tone: Tone::Success,
            },
            Err(e) => SlashAction::Message {
                output: format!("gagal memadatkan: {e}"),
                tone: Tone::Error,
            },
        };
    }

    if text == "/clear" {
        session.reset();
        return SlashAction::Cleared {
            output: "konteks di-reset".to_string(),
        };
    }

    if text == "/reset" {
        return match session.ports.config.reset_all() {
            Ok(()) => SlashAction::ResetAll,
            Err(e) => SlashAction::Message {
                output: format!("gagal mereset: {e}"),
                tone: Tone::Error,
            },
        };
    }

    SlashAction::NotHandled
}
