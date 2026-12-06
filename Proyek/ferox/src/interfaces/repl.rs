//! Interface REPL — delivery adapter teks murni (`rustyline` untuk TTY + `BufRead` untuk pipe).
//!
//! Seluruh agent loop & slash command didelegasikan ke lapisan `application/`.

use crate::application::run_turn::run_turn;
use crate::application::slash_commands::{dispatch_slash_command, SlashAction, Surface, Tone};
use crate::domain::ports::{LlmPort, TurnEvent};
use crate::interfaces::cli::container::create_agent_session;
use crate::interfaces::{build_exit_summary, copy_to_clipboard, print_exit_session_summary};
use anyhow::Result;
use rustyline::error::ReadlineError;
use rustyline::DefaultEditor;
use std::collections::HashSet;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const DIM: &str = "\x1b[2m";
const CYAN: &str = "\x1b[36m";
const YELLOW: &str = "\x1b[33m";
const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const RESET: &str = "\x1b[0m";

enum InputReader {
    Tty(Box<DefaultEditor>),
    Pipe(io::Lines<io::BufReader<io::Stdin>>),
}

impl InputReader {
    fn new() -> Self {
        if io::stdin().is_terminal() {
            if let Ok(ed) = DefaultEditor::new() {
                return Self::Tty(Box::new(ed));
            }
        }
        Self::Pipe(io::BufReader::new(io::stdin()).lines())
    }

    fn ask(&mut self, prompt: &str) -> Option<String> {
        match self {
            Self::Tty(ed) => match ed.readline(prompt) {
                Ok(line) => {
                    if !line.trim().is_empty() {
                        let _ = ed.add_history_entry(&line);
                    }
                    Some(line)
                }
                Err(ReadlineError::Interrupted | ReadlineError::Eof) => None,
                Err(_) => None,
            },
            Self::Pipe(lines) => {
                print!("{prompt}");
                let _ = io::stdout().flush();
                match lines.next() {
                    Some(Ok(line)) => Some(line),
                    _ => None,
                }
            }
        }
    }
}

fn color_tone(tone: Tone, text: &str) -> String {
    match tone {
        Tone::Success => format!("{GREEN}{text}{RESET}"),
        Tone::Warn => format!("{YELLOW}{text}{RESET}"),
        Tone::Error => format!("{RED}{text}{RESET}"),
        Tone::Info => text.to_string(),
    }
}

async fn handle_repl_model(
    client: &dyn LlmPort,
    reader: &Arc<Mutex<InputReader>>,
    arg: &str,
) {
    let mut models = Vec::new();
    let mut fetch_err = None;
    match client
        .fetch_models(if arg.is_empty() { None } else { Some(arg) })
        .await
    {
        Ok(list) => models = list,
        Err(e) => {
            println!("{RED}{e}{RESET}");
            println!("{DIM}ketik manual: /model <model-id>{RESET}");
            fetch_err = Some(e);
            if arg.is_empty() {
                return;
            }
        }
    }

    if fetch_err.is_some() {
        return;
    }
    if !arg.is_empty() && models.iter().any(|m| m == arg) {
        client.set_model(arg.to_string());
        println!("{GREEN}model diganti → {arg}{RESET}");
        return;
    }
    if models.is_empty() {
        println!("{YELLOW}tidak ada model yang cocok{RESET}");
        return;
    }

    println!(
        "{DIM}model tersedia (filter: \"{}\", {} ditampilkan):{RESET}",
        if arg.is_empty() { "semua" } else { arg },
        models.len()
    );
    for (i, m) in models.iter().enumerate() {
        println!("  {CYAN}{:>2}{RESET}. {m}", i + 1);
    }

    let pick = reader
        .lock()
        .unwrap()
        .ask(&format!("{YELLOW}pilih nomor (enter=batal, atau ketik model-id): {RESET}"))
        .unwrap_or_default();
    let trimmed = pick.trim();
    if trimmed.is_empty() {
        println!("{DIM}dibatalkan{RESET}");
        return;
    }
    let chosen = match trimmed.parse::<usize>() {
        Ok(n) if n.to_string() == trimmed && n >= 1 && n <= models.len() => models[n - 1].clone(),
        _ => trimmed.to_string(),
    };
    client.set_model(chosen.clone());
    println!("{GREEN}model diganti → {chosen}{RESET}");
}

pub async fn run_repl(
    client: Arc<dyn LlmPort>,
    cwd: PathBuf,
    no_stream: bool,
    resume: Option<&str>,
    sandbox: bool,
) -> Result<()> {
    let reader = Arc::new(Mutex::new(InputReader::new()));
    let mut session = create_agent_session(client.clone(), cwd.clone(), sandbox, true).await;

    if let Some(ref_str) = resume {
        let res = session.resume(ref_str);
        if res.ok {
            println!("{GREEN}sesi dimuat: {} ({} turn){RESET}", res.id, res.turns);
        } else {
            println!("{YELLOW}{} — mulai sesi baru{RESET}", res.reason);
        }
    }

    println!(
        "{DIM}agent {} @ {} — cwd {}{RESET}",
        client.model(),
        client.base_url(),
        cwd.display()
    );
    if let Some(mcp) = session.mcp.as_deref() {
        let count = mcp.tool_defs().len();
        if count > 0 {
            println!(
                "{DIM}mcp: {} server aktif, {} tool{RESET}",
                mcp.connected_count(),
                count
            );
        }
    }
    println!("{DIM}type your request; /help commands, /clear reset, /quit quit{RESET}\n");

    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        if let Ok(Some(info)) = session.ports.updater.check_update(false).await {
            println!(
                "{YELLOW}⬆ Update tersedia: ferox v{} → v{} — ketik /update atau `ferox --update`{RESET}\n",
                info.current_version, info.latest_version
            );
        }
    }

    let mut did_reset = false;
    loop {
        // Auto-resume (P03 Fase 2c): intent limit usage yang sudah jatuh tempo
        // dijalankan sebelum membaca input baru.
        let pending_resume = session
            .ports
            .config
            .load_pending_resume()
            .filter(|p| p.session_id == session.id);
        let input = if let Some(p) = pending_resume {
            let now_ms = chrono::Utc::now().timestamp_millis();
            if p.resume_at <= now_ms {
                session.ports.config.save_pending_resume(&None);
                println!(
                    "{YELLOW}⏳ auto-resume: limit sudah reset — melanjutkan prompt tersimpan…{RESET}"
                );
                Some(p.prompt)
            } else {
                let when = chrono::DateTime::from_timestamp_millis(p.resume_at)
                    .map(|dt| dt.format("%H:%M").to_string())
                    .unwrap_or_else(|| "?".to_string());
                println!("{DIM}⏳ 1 prompt menunggu auto-resume pada {when} (/queue untuk antrean){RESET}");
                let guarded = {
                    let mut guard = reader.lock().unwrap();
                    guard.ask(&format!("{CYAN}you> {RESET}"))
                };
                guarded
            }
        } else {
            // Scheduled tasks (P03 Fase 2d): tugas jatuh tempo dieksekusi sebelum input baru.
            let now_ms = chrono::Utc::now().timestamp_millis();
            let mut tasks = session.ports.config.load_schedules();
            let due_idx = tasks
                .iter()
                .position(|t| t.enabled && t.next_run_ms <= now_ms);
            if let Some(idx) = due_idx {
                let spec = tasks[idx].spec.clone();
                tasks[idx].last_run_ms = Some(now_ms);
                tasks[idx].next_run_ms = spec.next_run_after(now_ms);
                session.ports.config.save_schedules(&tasks);
                println!(
                    "{YELLOW}⏰ tugas terjadwal [{}] jatuh tempo — mengeksekusi…{RESET}",
                    spec.as_str()
                );
                Some(tasks[idx].prompt.clone())
            } else {
                let guarded = {
                    let mut guard = reader.lock().unwrap();
                    guard.ask(&format!("{CYAN}you> {RESET}"))
                };
                guarded
            }
        };
        let Some(line) = input else {
            println!("{DIM}\nstdin ditutup{RESET}");
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let mut run_override: Option<String> = None;
        match dispatch_slash_command(&mut session, trimmed, Surface::Repl).await {
            SlashAction::Exit => break,
            SlashAction::Model { arg } => {
                let before = client.model();
                handle_repl_model(client.as_ref(), &reader, &arg).await;
                let after = client.model();
                if after != before {
                    session.persist_model(&after);
                }
                continue;
            }
            SlashAction::Copy { text } => {
                match copy_to_clipboard(&text) {
                    Ok(()) => println!("{GREEN}disalin ke clipboard ({} karakter){RESET}", text.chars().count()),
                    Err(err) => println!("{RED}gagal menyalin: {err}{RESET}"),
                }
                continue;
            }
            SlashAction::ResetAll => {
                did_reset = true;
                break;
            }
            SlashAction::UndoPrompt { output, .. }
            | SlashAction::SkillsPrompt { output, .. }
            | SlashAction::SkillSearchPrompt { output, .. } => {
                println!("{output}");
                continue;
            }
            SlashAction::ResumePrompt { sessions, output } => {
                println!("{output}");
                if sessions.is_empty() {
                    continue;
                }
                let pick = reader
                    .lock()
                    .unwrap()
                    .ask(&format!("{YELLOW}pilih nomor/id sesi (enter=batal): {RESET}"))
                    .unwrap_or_default();
                let ref_str = pick.trim();
                if ref_str.is_empty() {
                    println!("{DIM}dibatalkan{RESET}");
                    continue;
                }
                let r = session.resume(ref_str);
                if r.ok {
                    let queue_note = if r.queued > 0 {
                        format!(" · {} antrean (`/queue` untuk lihat, `/queue run` jalankan)", r.queued)
                    } else {
                        String::new()
                    };
                    println!("{GREEN}sesi dimuat: {} ({} turn){queue_note}{RESET}", r.id, r.turns);
                } else {
                    println!("{RED}{}{RESET}", r.reason);
                }
                continue;
            }
            SlashAction::SandboxChanged { output } => {
                println!("{output}");
                continue;
            }
            SlashAction::RunPrompt { text, output, tone } => {
                println!("{}", color_tone(tone, &output));
                run_override = Some(text);
            }
            SlashAction::ToggleMouseCapture
            | SlashAction::SubagentsPrompt
            | SlashAction::SubagentsStop => {
                continue;
            }
            SlashAction::Cleared { output } => {
                println!("{DIM}{output}{RESET}");
                continue;
            }
            SlashAction::HistoryReplaced { output, tone }
            | SlashAction::Message { output, tone } => {
                println!("{}", color_tone(tone, &output));
                continue;
            }
            SlashAction::NotHandled => {}
        }

        let reader_confirm = reader.clone();
        let mut confirm = |q: String| {
            let r = reader_confirm.clone();
            Box::pin(async move {
                let ans = r
                    .lock()
                    .unwrap()
                    .ask(&format!("\n{YELLOW}? {q} (y/N) {RESET}"))
                    .unwrap_or_default();
                ans.trim().to_lowercase().starts_with('y')
            }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>
        };

        let mut streamed = false;
        let mut showed_thinking = false;
        let mut announced_tools: HashSet<usize> = HashSet::new();
        let mut tool_ended_nl = true;

        let mut on_event = |ev: TurnEvent| match ev {
            TurnEvent::RoundStart { round, max_rounds } => {
                showed_thinking = false;
                announced_tools.clear();
                if max_rounds == 0 {
                    println!("{DIM}  … ronde {round}: menghubungi model…{RESET}");
                } else {
                    println!("{DIM}  … ronde {round}/{max_rounds}: menghubungi model…{RESET}");
                }
            }
            TurnEvent::Status(msg) => {
                println!("{YELLOW}  ↻ {msg}{RESET}");
            }
            TurnEvent::ReasoningDelta(chunk) => {
                if !showed_thinking {
                    print!("{DIM}  💭 ");
                    showed_thinking = true;
                }
                print!("{DIM}{chunk}{RESET}");
                let _ = io::stdout().flush();
            }
            TurnEvent::ToolCallDelta {
                index,
                name,
                arg_bytes,
            } => {
                if arg_bytes > 0 && announced_tools.insert(index) {
                    if showed_thinking {
                        println!();
                        showed_thinking = false;
                    }
                    println!("{DIM}  … menyiapkan tool: {name}{RESET}");
                }
            }
            TurnEvent::ContentDelta(t) => {
                if showed_thinking {
                    println!();
                    showed_thinking = false;
                }
                if !streamed {
                    print!("{GREEN}agent> {RESET}");
                    streamed = true;
                }
                print!("{t}");
                let _ = io::stdout().flush();
            }
            TurnEvent::AssistantMessage { content, .. } => {
                if showed_thinking {
                    println!();
                    showed_thinking = false;
                }
                if streamed {
                    println!();
                    streamed = false;
                } else if let Some(text) = content.filter(|s| !s.is_empty()) {
                    println!("{GREEN}agent> {RESET}{text}");
                }
            }
            TurnEvent::ToolStart { name, summary, .. } => {
                tool_ended_nl = true;
                println!("{DIM}  ⚙ {name} {summary}{RESET}");
            }
            TurnEvent::ToolOutput { chunk, .. } => {
                if !chunk.is_empty() {
                    print!("{DIM}{chunk}{RESET}");
                    let _ = io::stdout().flush();
                    tool_ended_nl = chunk.ends_with('\n');
                }
            }
            TurnEvent::SubagentProgress {
                id,
                role,
                round,
                status,
                done,
                error,
                ..
            } => {
                let (col, icon) = if done && error {
                    (RED, "✗")
                } else if done {
                    (GREEN, "✓")
                } else {
                    (CYAN, "↳")
                };
                println!("{col}  {icon} [subagent #{id} · {role} r{round}] {status}{RESET}");
                tool_ended_nl = true;
            }
            TurnEvent::ToolResult {
                name,
                result,
                error,
                duration_ms,
                ..
            } => {
                if !tool_ended_nl {
                    println!();
                    tool_ended_nl = true;
                }
                let dur = if duration_ms < 1000 {
                    format!("{duration_ms}ms")
                } else {
                    format!("{:.1}s", duration_ms as f64 / 1000.0)
                };
                if error {
                    let msg = result.strip_prefix("ERROR:").unwrap_or(&result).trim();
                    println!("{RED}  ✗ {name}: {msg} ({dur}){RESET}");
                } else {
                    println!("{DIM}  ✓ {name} selesai ({dur}){RESET}");
                }
            }
            TurnEvent::MaxRounds(max) => {
                println!(
                    "{YELLOW}⏸ Mencapai batas {max} langkah tool dalam 1 giliran — ketik 'lanjutkan' untuk meneruskan.{RESET}"
                );
            }
            TurnEvent::SteeredUserMessage(text) => {
                println!("\n❯ {text}");
            }
            TurnEvent::Usage(_) => {}
        };

        let prompt_text = run_override.unwrap_or_else(|| trimmed.to_string());
        if let Err(err) =
            run_turn(&mut session, &prompt_text, !no_stream, true, &mut confirm, &mut on_event).await
        {
            if showed_thinking || streamed {
                println!();
            }
            println!("{RED}error: {err}{RESET}");
        }
    }

    if did_reset {
        session.close();
        println!("\n{GREEN}✓ Reset total selesai{RESET} — konfigurasi, sesi, checkpoint, dan riwayat dihapus.");
        println!("Jalankan {CYAN}ferox{RESET} untuk memulai ulang dari Setup Awal.");
        return Ok(());
    }
    let turns = session.messages.iter().filter(|m| m.role == "user").count();
    if turns > 0 {
        session.save(true);
    }
    let exit_summary = build_exit_summary(&session);
    session.close();
    print_exit_session_summary(&exit_summary, true);
    Ok(())
}
