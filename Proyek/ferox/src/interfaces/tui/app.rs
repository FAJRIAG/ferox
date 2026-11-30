//! Interface TUI — controller async berbasis `ratatui` + `crossterm`.
//!
//! Fitur harian lengkap:
//!   - Welcome hero dashboard & top status bar persisten + context-window pressure gauge
//!   - Input multi-baris (`Shift+Enter` / `Alt+Enter` / `Ctrl+J`) & bracketed paste
//!   - Prompt history persisten (`↑`/`↓`, disimpan di `~/.config/ferox/history.txt`)
//!   - Mouse wheel scroll + `PgUp`/`PgDn`
//!   - Autocomplete popup `/` (Slash Commands) dan `@` (Workspace Files patuh `.gitignore`)
//!   - Picker interaktif modal untuk `/model`, `/resume`, `/undo`, dan `/skills`
//!   - Live ActivityPanel (spinner, fase, retry/auto-compact status, ronde, timer, reasoning, run_bash stdout)
//!   - Pembatalan instan via `Esc` tanpa merusak sesi + ConfirmDialog (`y`/`n`) + mode persisten (`Shift+Tab`)
//!   - Keluar bersih kapan saja (`/quit`, `/exit`, `/q`, `Ctrl+C`, `Ctrl+D`) + cetak perintah `--resume`

use crate::application::agent_session::AgentSession;
use crate::application::run_turn::run_turn;
use crate::application::slash_commands::{
    dispatch_slash_command, filter_slash_commands, is_known_slash_command, SlashAction, Surface,
    Tone,
};
use crate::domain::conversation::message::{
    messages_to_blocks, rollback_failed_turn, RenderBlock,
};
use crate::domain::conversation::usage::{context_pressure, format_token_count};
use crate::domain::ports::{LlmPort, TurnEvent};
use crate::interfaces::cli::container::create_agent_session;
use crate::interfaces::tui::ui::{
    render_ui, short_model, ActivityState, DashboardMeta, FilePopupSnapshot, ListPickerState,
    PickerItem, PickerKind, SlashPopupSnapshot, UiSnapshot,
};
use crate::interfaces::{build_exit_summary, copy_to_clipboard, print_exit_session_summary};
use anyhow::Result;
use chrono::DateTime;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures_util::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use url::Url;

use crate::application::tool_registry::builtin_tool_defs;
const MAX_AT_FILES: usize = 1500;

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableBracketedPaste,
            EnableMouseCapture
        )?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen
        );
    }
}

enum BgMessage {
    TurnEv(TurnEvent),
    ConfirmRequest {
        question: String,
        reply: oneshot::Sender<bool>,
    },
    TurnDone {
        session: Box<AgentSession>,
        error: Option<String>,
        cancelled: bool,
    },
    SlashDone {
        session: Box<AgentSession>,
        action: SlashAction,
    },
    ModelsFetched {
        arg: String,
        result: Result<Vec<String>, String>,
    },
    ModelsCancelled,
    UpdateChecked(Option<String>),
}

fn provider_host(base_url: &str) -> String {
    Url::parse(base_url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_else(|| base_url.to_string())
}

fn collect_meta(session: &AgentSession) -> DashboardMeta {
    let cwd_str = session.cwd.to_string_lossy();
    let builtin_tools = builtin_tool_defs().len();
    let total_tools = session.all_tools().len();
    let skills = session.ports.skills.discover(&session.cwd);
    let saved = session.ports.sessions.list(Some(&cwd_str), 20);
    let recent_preview = saved
        .first()
        .map(|s| s.preview.clone())
        .filter(|p| !p.trim().is_empty());
    let model = session.client.model();
    let (used_tok, win_tok, pct) = context_pressure(&session.messages, &model);
    let ctx_label = format!(
        "~{}/{} ({pct}%)",
        format_token_count(used_tok),
        format_token_count(win_tok)
    );
    DashboardMeta {
        session_id: session.id.clone(),
        builtin_tools,
        mcp_tools: total_tools.saturating_sub(builtin_tools),
        skill_count: skills.len(),
        active_skill_count: session.active_skills.len(),
        saved_sessions: saved.len(),
        recent_session_preview: recent_preview,
        perm_rules_count: session.permissions.allow.len() + session.permissions.deny.len(),
        ctx_label,
        ctx_pct: pct,
    }
}

pub async fn run_tui(
    client: Arc<dyn LlmPort>,
    mut cwd: PathBuf,
    initial_prompt: Option<String>,
    stream: bool,
    resume: Option<&str>,
    sandbox: bool,
) -> Result<()> {
    let mut session = create_agent_session(client.clone(), cwd.clone(), sandbox, true).await;
    let mut blocks: Vec<RenderBlock> = Vec::new();
    if let Some(ref_str) = resume {
        let res = session.resume(ref_str);
        if res.ok {
            blocks = messages_to_blocks(&session.messages);
            blocks.push(RenderBlock::Assistant {
                text: format!("sesi dimuat: {} ({} turn)", res.id, res.turns),
            });
        } else {
            blocks.push(RenderBlock::Assistant {
                text: format!("{} — mulai sesi baru", res.reason),
            });
        }
    }

    let saved_prefs = session.ports.config.load_preferences();
    let mut mode: &'static str = if saved_prefs.mode.as_deref() == Some("confirm") {
        "confirm"
    } else {
        "auto"
    };
    let mut prompt_history: Vec<String> = session.ports.config.load_history();
    let mut history_pos: Option<usize> = None;
    let mut history_draft = String::new();

    let mut workspace_files: Vec<String> = session
        .ports
        .fs_tools
        .list_workspace_files(&cwd, MAX_AT_FILES);

    let mut meta = collect_meta(&session);
    let mut exit_summary = build_exit_summary(&session);
    let mut footer_usage = session.usage.format_footer(&session.messages);

    let guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let host = provider_host(client.base_url());
    let mut cwd_str = cwd.to_string_lossy().into_owned();
    let version = env!("CARGO_PKG_VERSION");

    let mut session_slot: Option<Box<AgentSession>> = Some(Box::new(session));
    let mut active_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut active_cancel: Option<oneshot::Sender<()>> = None;
    let (bg_tx, mut bg_rx) = mpsc::unbounded_channel::<BgMessage>();
    let mut latest_update: Option<String> = None;

    // Cek rilis terbaru secara non-blocking (0ms delay startup)
    if let Some(sess) = session_slot.as_deref() {
        let upd = sess.ports.updater.clone();
        let tx = bg_tx.clone();
        tokio::spawn(async move {
            if let Ok(info) = upd.check_update(false).await {
                let _ = tx.send(BgMessage::UpdateChecked(info.map(|i| i.latest_version)));
            }
        });
    }

    let mut input = initial_prompt.unwrap_or_default();
    let mut cursor: usize = input.chars().count();
    let mut current_sandbox = sandbox;
    let mut busy = false;
    let mut busy_started: Option<Instant> = None;
    let mut spinner_tick: usize = 0;
    let mut activity = ActivityState::default();
    let mut pending_confirm: Option<(String, oneshot::Sender<bool>)> = None;
    let mut list_picker: Option<ListPickerState> = None;
    let mut slash_index: usize = 0;
    let mut slash_dismissed = false;
    let mut at_index: usize = 0;
    let mut at_dismissed = false;
    let mut scroll_from_bottom: u16 = 0;

    let mut events = EventStream::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(80));
    let mut should_quit = false;
    let mut did_reset = false;

    while !should_quit {
        let elapsed_ms = busy_started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        let model_now = client.model();

        let no_modal = !busy && pending_confirm.is_none() && list_picker.is_none();
        let slash_open = no_modal
            && !slash_dismissed
            && input.starts_with('/')
            && !input.contains(' ')
            && !input.contains('\n');
        let slash_items = if slash_open {
            filter_slash_commands(&input)
        } else {
            Vec::new()
        };
        if !slash_items.is_empty() && slash_index >= slash_items.len() {
            slash_index = slash_items.len() - 1;
        }
        let slash_popup = if slash_open {
            Some(SlashPopupSnapshot {
                query: &input,
                items: &slash_items,
                selected: slash_index,
            })
        } else {
            None
        };

        let at_ctx = if no_modal && !slash_open && !at_dismissed {
            extract_at_query(&input, cursor)
        } else {
            None
        };
        let at_items: Vec<String> = match &at_ctx {
            Some((_, _, q)) => filter_workspace_files(&workspace_files, q),
            None => Vec::new(),
        };
        if !at_items.is_empty() && at_index >= at_items.len() {
            at_index = at_items.len() - 1;
        }
        let file_popup = at_ctx.as_ref().map(|(_, _, q)| FilePopupSnapshot {
            query: q.as_str(),
            items: &at_items,
            selected: at_index,
        });

        let snap = UiSnapshot {
            version,
            host: &host,
            cwd: &cwd_str,
            model: &model_now,
            mode,
            sandbox: current_sandbox,
            footer_usage: &footer_usage,
            meta: &meta,
            blocks: &blocks,
            busy,
            spinner_tick,
            elapsed_ms,
            activity: &activity,
            confirm_question: pending_confirm.as_ref().map(|(q, _)| q.as_str()),
            list_picker: list_picker.as_ref(),
            slash_popup,
            file_popup,
            input: &input,
            cursor,
            scroll_from_bottom,
            update_available: latest_update.as_deref(),
        };
        terminal.draw(|f| render_ui(f, &snap))?;

        tokio::select! {
            _ = ticker.tick() => {
                if busy {
                    spinner_tick = spinner_tick.wrapping_add(1);
                }
            }
            maybe_bg = bg_rx.recv() => {
                if let Some(msg) = maybe_bg {
                    match msg {
                        BgMessage::TurnEv(ev) => match ev {
                            TurnEvent::RoundStart { round, max_rounds } => {
                                activity.phase = "Menghubungi model…".to_string();
                                activity.round = round;
                                activity.max_rounds = max_rounds;
                                activity.reasoning.clear();
                                activity.tool_output.clear();
                                activity.live_text.clear();
                            }
                            TurnEvent::Status(status_msg) => {
                                activity.phase = status_msg;
                            }
                            TurnEvent::ReasoningDelta(chunk) => {
                                activity.phase = "Model berpikir…".to_string();
                                activity.reasoning.push_str(&chunk);
                                trim_tail_chars(&mut activity.reasoning, 4000);
                            }
                            TurnEvent::ToolCallDelta { name, arg_bytes, .. } => {
                                activity.phase = if arg_bytes > 0 {
                                    format!("Menyiapkan tool: {name} ({arg_bytes} B)…")
                                } else {
                                    format!("Menyiapkan tool: {name}…")
                                };
                            }
                            TurnEvent::ContentDelta(chunk) => {
                                activity.phase = "Menulis jawaban…".to_string();
                                activity.reasoning.clear();
                                activity.live_text.push_str(&chunk);
                                scroll_from_bottom = 0;
                            }
                            TurnEvent::AssistantMessage { content, streamed_text, .. } => {
                                activity.live_text.clear();
                                activity.reasoning.clear();
                                let text = content.filter(|s| !s.is_empty()).unwrap_or(streamed_text);
                                if !text.is_empty() {
                                    blocks.push(RenderBlock::Assistant { text });
                                    scroll_from_bottom = 0;
                                }
                            }
                            TurnEvent::ToolStart { name, summary, round } => {
                                let clip: String = summary.chars().take(60).collect();
                                activity.phase = if clip.is_empty() {
                                    format!("Menjalankan ⚙ {name}")
                                } else {
                                    format!("Menjalankan ⚙ {name} {clip}")
                                };
                                activity.round = round;
                                activity.tool_output.clear();
                                activity.reasoning.clear();
                            }
                            TurnEvent::ToolOutput { chunk, .. } => {
                                activity.tool_output.push_str(&chunk);
                                trim_tail_chars(&mut activity.tool_output, 4000);
                            }
                            TurnEvent::ToolResult { name, summary, result, error, duration_ms } => {
                                activity.tool_output.clear();
                                blocks.push(RenderBlock::Tool {
                                    name,
                                    summary,
                                    result,
                                    error,
                                    duration_ms: Some(duration_ms),
                                });
                                scroll_from_bottom = 0;
                            }
                            TurnEvent::MaxRounds(max) => {
                                blocks.push(RenderBlock::Assistant {
                                    text: format!(
                                        "⏸ Mencapai batas {max} langkah tool dalam 1 giliran — ketik `lanjutkan` untuk meneruskan."
                                    ),
                                });
                            }
                            TurnEvent::Usage(_) => {}
                        },
                        BgMessage::ConfirmRequest { question, reply } => {
                            if mode == "auto" {
                                blocks.push(RenderBlock::Tool {
                                    name: "confirm".to_string(),
                                    summary: question.lines().next().unwrap_or("").to_string(),
                                    result: "AUTO-APPROVED (auto mode)".to_string(),
                                    error: false,
                                    duration_ms: None,
                                });
                                let _ = reply.send(true);
                            } else {
                                pending_confirm = Some((question, reply));
                            }
                        }
                        BgMessage::TurnDone {
                            session,
                            error,
                            cancelled,
                        } => {
                            active_task = None;
                            active_cancel = None;
                            busy = false;
                            busy_started = None;
                            let partial_text = std::mem::take(&mut activity.live_text);
                            activity = ActivityState::default();
                            footer_usage = session.usage.format_footer(&session.messages);
                            current_sandbox = session.sandbox;
                            meta = collect_meta(&session);
                            exit_summary = build_exit_summary(&session);
                            workspace_files = session
                                .ports
                                .fs_tools
                                .list_workspace_files(&cwd, MAX_AT_FILES);
                            session_slot = Some(session);
                            if cancelled {
                                if !partial_text.trim().is_empty() {
                                    blocks.push(RenderBlock::Assistant {
                                        text: format!("{partial_text}\n\n⏹ Dihentikan (Esc)"),
                                    });
                                } else {
                                    blocks.push(RenderBlock::Assistant {
                                        text: "⏹ Proses dihentikan (Esc)".to_string(),
                                    });
                                }
                            } else if let Some(err) = error {
                                blocks.push(RenderBlock::Assistant {
                                    text: format!("error: {err}"),
                                });
                            }
                            scroll_from_bottom = 0;
                        }
                        BgMessage::SlashDone { session, action } => {
                            active_task = None;
                            active_cancel = None;
                            busy = false;
                            busy_started = None;
                            activity = ActivityState::default();
                            current_sandbox = session.sandbox;
                            let next_cwd = session.cwd.to_string_lossy().into_owned();
                            if next_cwd != cwd_str {
                                cwd_str = next_cwd;
                                cwd = session.cwd.clone();
                                workspace_files = session
                                    .ports
                                    .fs_tools
                                    .list_workspace_files(&cwd, MAX_AT_FILES);
                            }
                            footer_usage = session.usage.format_footer(&session.messages);
                            meta = collect_meta(&session);
                            exit_summary = build_exit_summary(&session);
                            match action {
                                SlashAction::Exit => {
                                    session_slot = Some(session);
                                    should_quit = true;
                                }
                                SlashAction::Model { arg } => {
                                    session_slot = Some(session);
                                    busy = true;
                                    busy_started = Some(Instant::now());
                                    activity.phase = "Memuat daftar model…".to_string();
                                    let c = client.clone();
                                    let tx = bg_tx.clone();
                                    let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
                                    active_cancel = Some(cancel_tx);
                                    active_task = Some(tokio::spawn(async move {
                                        let filter = if arg.is_empty() { None } else { Some(arg.as_str()) };
                                        tokio::select! {
                                            biased;
                                            _ = cancel_rx => {
                                                let _ = tx.send(BgMessage::ModelsCancelled);
                                            }
                                            res = c.fetch_models(filter) => {
                                                let result = res.map_err(|e| e.to_string());
                                                let _ = tx.send(BgMessage::ModelsFetched { arg, result });
                                            }
                                        }
                                    }));
                                }
                                SlashAction::ResumePrompt { sessions, output } => {
                                    session_slot = Some(session);
                                    if sessions.is_empty() {
                                        blocks.push(RenderBlock::Assistant { text: output });
                                    } else {
                                        let items = sessions
                                            .into_iter()
                                            .map(|s| {
                                                let when = DateTime::from_timestamp_millis(s.updated_at)
                                                    .map(|dt| dt.format("%m-%d %H:%M").to_string())
                                                    .unwrap_or_else(|| "?".to_string());
                                                PickerItem {
                                                    id: s.id.clone(),
                                                    primary: s.id,
                                                    secondary: format!("[{when}] {}", s.preview),
                                                    badge: format!("{} turn", s.turns),
                                                }
                                            })
                                            .collect();
                                        list_picker = Some(ListPickerState {
                                            kind: PickerKind::Resume,
                                            title: "Lanjutkan Sesi (/resume)".to_string(),
                                            allow_literal: false,
                                            items,
                                            filter: String::new(),
                                            index: 0,
                                        });
                                    }
                                    scroll_from_bottom = 0;
                                }
                                SlashAction::UndoPrompt { checkpoints, output } => {
                                    session_slot = Some(session);
                                    if checkpoints.is_empty() {
                                        blocks.push(RenderBlock::Assistant { text: output });
                                    } else {
                                        let items = checkpoints
                                            .into_iter()
                                            .rev()
                                            .map(|cp| {
                                                let when = DateTime::from_timestamp_millis(cp.created_at)
                                                    .map(|dt| dt.format("%H:%M:%S").to_string())
                                                    .unwrap_or_else(|| "?".to_string());
                                                PickerItem {
                                                    id: cp.index.to_string(),
                                                    primary: format!("[{when}] {}", cp.label),
                                                    secondary: cp.files.join(", "),
                                                    badge: format!("{} file", cp.files.len()),
                                                }
                                            })
                                            .collect();
                                        list_picker = Some(ListPickerState {
                                            kind: PickerKind::Undo,
                                            title: "Pulihkan Checkpoint (/undo)".to_string(),
                                            allow_literal: false,
                                            items,
                                            filter: String::new(),
                                            index: 0,
                                        });
                                    }
                                    scroll_from_bottom = 0;
                                }
                                SlashAction::SkillsPrompt { mut skills, output } => {
                                    skills.sort_by_key(|sk| !session.is_skill_active(&sk.name));
                                    if skills.is_empty() {
                                        blocks.push(RenderBlock::Assistant { text: output });
                                    } else {
                                        let items = skills
                                            .into_iter()
                                            .map(|sk| {
                                                let badge = if session.is_skill_active(&sk.name) {
                                                    "[★ AKTIF]".to_string()
                                                } else if sk.source == "built-in" {
                                                    "[built-in]".to_string()
                                                } else {
                                                    "[lokal]".to_string()
                                                };
                                                PickerItem {
                                                    id: sk.name.clone(),
                                                    primary: sk.name,
                                                    secondary: sk.description,
                                                    badge,
                                                }
                                            })
                                            .collect();
                                        list_picker = Some(ListPickerState {
                                            kind: PickerKind::Skill,
                                            title: "Skill — Enter untuk Aktifkan/Nonaktifkan atau Cari skills.sh".to_string(),
                                            allow_literal: false,
                                            items,
                                            filter: String::new(),
                                            index: 0,
                                        });
                                    }
                                    session_slot = Some(session);
                                    scroll_from_bottom = 0;
                                }
                                SlashAction::SkillSearchPrompt {
                                    query,
                                    results,
                                    output,
                                } => {
                                    session_slot = Some(session);
                                    if results.is_empty() {
                                        blocks.push(RenderBlock::Assistant { text: output });
                                    } else {
                                        let items = results
                                            .into_iter()
                                            .map(|r| PickerItem {
                                                id: r.id,
                                                primary: r.name,
                                                secondary: r.source,
                                                badge: format!(
                                                    "{} installs",
                                                    format_token_count(r.installs)
                                                ),
                                            })
                                            .collect();
                                        list_picker = Some(ListPickerState {
                                            kind: PickerKind::SkillInstall,
                                            title: format!(
                                                "skills.sh: \"{query}\" — Enter untuk install"
                                            ),
                                            allow_literal: false,
                                            items,
                                            filter: String::new(),
                                            index: 0,
                                        });
                                    }
                                    scroll_from_bottom = 0;
                                }
                                SlashAction::Copy { text } => {
                                    session_slot = Some(session);
                                    let msg = match copy_to_clipboard(&text) {
                                        Ok(()) => format!(
                                            "✓ Jawaban asisten terakhir disalin ke clipboard ({} karakter)",
                                            text.chars().count()
                                        ),
                                        Err(e) => format!("gagal menyalin ke clipboard: {e}"),
                                    };
                                    blocks.push(RenderBlock::Assistant { text: msg });
                                    scroll_from_bottom = 0;
                                }
                                SlashAction::ResetAll => {
                                    session_slot = Some(session);
                                    did_reset = true;
                                    should_quit = true;
                                }
                                SlashAction::SandboxChanged { output } => {
                                    session_slot = Some(session);
                                    blocks.push(RenderBlock::Assistant { text: output });
                                }
                                SlashAction::Cleared { .. } => {
                                    blocks.clear();
                                    scroll_from_bottom = 0;
                                    session_slot = Some(session);
                                }
                                SlashAction::HistoryReplaced { output, .. } => {
                                    blocks = messages_to_blocks(&session.messages);
                                    blocks.push(RenderBlock::Assistant { text: output });
                                    scroll_from_bottom = 0;
                                    session_slot = Some(session);
                                }
                                SlashAction::Message { output, .. } => {
                                    if output.starts_with("✓ Berhasil memperbarui ferox") {
                                        latest_update = None;
                                    }
                                    blocks.push(RenderBlock::Assistant { text: output });
                                    scroll_from_bottom = 0;
                                    session_slot = Some(session);
                                }
                                SlashAction::NotHandled => {
                                    session_slot = Some(session);
                                }
                            }
                        }
                        BgMessage::UpdateChecked(found) => {
                            latest_update = found;
                        }
                        BgMessage::ModelsCancelled => {
                            active_task = None;
                            active_cancel = None;
                            busy = false;
                            busy_started = None;
                            activity = ActivityState::default();
                            blocks.push(RenderBlock::Assistant {
                                text: "⏹ Memuat daftar model dibatalkan (Esc)".to_string(),
                            });
                            scroll_from_bottom = 0;
                        }
                        BgMessage::ModelsFetched { arg, result } => {
                            active_task = None;
                            active_cancel = None;
                            busy = false;
                            busy_started = None;
                            activity = ActivityState::default();
                            let active_model = client.model();
                            match result {
                                Ok(models) => {
                                    if !arg.is_empty() && (models.iter().any(|m| m == &arg) || models.is_empty()) {
                                        client.set_model(arg.clone());
                                        if let Some(sess) = session_slot.as_deref() {
                                            sess.persist_model(&arg);
                                            meta = collect_meta(sess);
                                        }
                                        blocks.push(RenderBlock::Assistant {
                                            text: format!("model diganti → {arg} (tersimpan)"),
                                        });
                                    } else if models.is_empty() {
                                        blocks.push(RenderBlock::Assistant {
                                            text: "tidak ada model yang cocok".to_string(),
                                        });
                                    } else {
                                        let items = models
                                            .into_iter()
                                            .map(|m| {
                                                let badge = if m == active_model {
                                                    "★ aktif".to_string()
                                                } else {
                                                    String::new()
                                                };
                                                PickerItem {
                                                    id: m.clone(),
                                                    primary: m,
                                                    secondary: String::new(),
                                                    badge,
                                                }
                                            })
                                            .collect();
                                        list_picker = Some(ListPickerState {
                                            kind: PickerKind::Model,
                                            title: format!("Pilih Model (aktif: {})", short_model(&active_model)),
                                            allow_literal: true,
                                            items,
                                            filter: String::new(),
                                            index: 0,
                                        });
                                    }
                                }
                                Err(err) => {
                                    if !arg.is_empty() {
                                        client.set_model(arg.clone());
                                        if let Some(sess) = session_slot.as_deref() {
                                            sess.persist_model(&arg);
                                            meta = collect_meta(sess);
                                        }
                                        blocks.push(RenderBlock::Assistant {
                                            text: format!("model diganti → {arg} (tersimpan)"),
                                        });
                                    } else {
                                        blocks.push(RenderBlock::Assistant {
                                            text: format!(
                                                "{err}\nmodel aktif: {}\nketik manual: /model <model-id>",
                                                client.model()
                                            ),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
            maybe_ev = events.next() => {
                let Some(Ok(ev)) = maybe_ev else { break; };
                match ev {
                    Event::Paste(raw) => {
                        if let Some(picker) = list_picker.as_mut() {
                            picker.filter.push_str(raw.trim());
                            picker.index = 0;
                        } else if pending_confirm.is_none() {
                            let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
                            insert_str_at(&mut input, &mut cursor, &normalized);
                            history_pos = None;
                            slash_index = 0;
                            slash_dismissed = false;
                            at_index = 0;
                            at_dismissed = false;
                        }
                    }
                    Event::Mouse(me) => match me.kind {
                        MouseEventKind::ScrollUp => {
                            if let Some(picker) = list_picker.as_mut() {
                                picker.index = picker.index.saturating_sub(1);
                            } else {
                                scroll_from_bottom = scroll_from_bottom.saturating_add(3);
                            }
                        }
                        MouseEventKind::ScrollDown => {
                            if let Some(picker) = list_picker.as_mut() {
                                let len = picker.filtered().len();
                                if len > 0 {
                                    picker.index = (picker.index + 1).min(len - 1);
                                }
                            } else {
                                scroll_from_bottom = scroll_from_bottom.saturating_sub(3);
                            }
                        }
                        _ => {}
                    },
                    Event::Key(key) => {
                        if key.kind != KeyEventKind::Press {
                            continue;
                        }
                        // Global keluar: Ctrl+C kapan saja, Ctrl+D saat input kosong
                        if key.modifiers.contains(KeyModifiers::CONTROL)
                            && (key.code == KeyCode::Char('c')
                                || (key.code == KeyCode::Char('d') && input.is_empty()))
                        {
                            should_quit = true;
                            continue;
                        }

                        // 1. Dialog konfirmasi y/n aktif
                        if pending_confirm.is_some() {
                            match key.code {
                                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                                    if let Some((_, tx)) = pending_confirm.take() {
                                        let _ = tx.send(true);
                                    }
                                }
                                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                                    if let Some((_, tx)) = pending_confirm.take() {
                                        let _ = tx.send(false);
                                    }
                                }
                                _ => {}
                            }
                            continue;
                        }

                        // 2. Overlay Unified ListPicker aktif (/model, /resume, /undo, /skills)
                        if let Some(mut picker) = list_picker.take() {
                            match handle_list_picker_key(key, &mut picker) {
                                PickerAction::KeepOpen => {
                                    list_picker = Some(picker);
                                }
                                PickerAction::Cancelled => {
                                    blocks.push(RenderBlock::Assistant {
                                        text: "pilihan dibatalkan".to_string(),
                                    });
                                }
                                PickerAction::Selected(chosen_id) => {
                                    if let Some(online_query) = chosen_id.strip_prefix("__skills_sh_find__:") {
                                        if let Some(mut sess) = session_slot.take() {
                                            let q = online_query.to_string();
                                            let cmd = format!("/skills find {q}");
                                            busy = true;
                                            busy_started = Some(Instant::now());
                                            activity = ActivityState {
                                                phase: format!("Mencari \"{q}\" di skills.sh…"),
                                                ..Default::default()
                                            };
                                            let tx = bg_tx.clone();
                                            let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
                                            active_cancel = Some(cancel_tx);
                                            active_task = Some(tokio::spawn(async move {
                                                let action = tokio::select! {
                                                    biased;
                                                    _ = cancel_rx => SlashAction::Message {
                                                        output: "⏹ Pencarian skills.sh dibatalkan (Esc)".to_string(),
                                                        tone: Tone::Warn,
                                                    },
                                                    act = dispatch_slash_command(&mut sess, &cmd, Surface::Tui) => act,
                                                };
                                                let _ = tx.send(BgMessage::SlashDone {
                                                    session: sess,
                                                    action,
                                                });
                                            }));
                                        }
                                    } else if picker.kind == PickerKind::SkillInstall {
                                        if let Some(mut sess) = session_slot.take() {
                                            let cmd = format!("/skills add {chosen_id}");
                                            busy = true;
                                            busy_started = Some(Instant::now());
                                            activity = ActivityState {
                                                phase: format!("Menginstall skill {chosen_id} dari skills.sh…"),
                                                ..Default::default()
                                            };
                                            let tx = bg_tx.clone();
                                            let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
                                            active_cancel = Some(cancel_tx);
                                            active_task = Some(tokio::spawn(async move {
                                                let action = tokio::select! {
                                                    biased;
                                                    _ = cancel_rx => SlashAction::Message {
                                                        output: "⏹ Instalasi skill dibatalkan (Esc)".to_string(),
                                                        tone: Tone::Warn,
                                                    },
                                                    act = dispatch_slash_command(&mut sess, &cmd, Surface::Tui) => act,
                                                };
                                                let _ = tx.send(BgMessage::SlashDone {
                                                    session: sess,
                                                    action,
                                                });
                                            }));
                                        }
                                    } else {
                                        apply_picker_selection(
                                            picker.kind,
                                            &chosen_id,
                                            client.as_ref(),
                                            session_slot.as_deref_mut(),
                                            &mut blocks,
                                            &mut meta,
                                            &mut exit_summary,
                                            &mut footer_usage,
                                        );
                                    }
                                    scroll_from_bottom = 0;
                                }
                            }
                            continue;
                        }

                        // 3a. Navigasi Slash Command Popup (`/`)
                        let popup_active = !busy
                            && !slash_dismissed
                            && input.starts_with('/')
                            && !input.contains(' ')
                            && !input.contains('\n');
                        if popup_active {
                            let items = filter_slash_commands(&input);
                            match key.code {
                                KeyCode::Up
                                | KeyCode::Char('p')
                                    if key.code == KeyCode::Up
                                        || key.modifiers.contains(KeyModifiers::CONTROL) =>
                                {
                                    if !items.is_empty() {
                                        slash_index = if slash_index == 0 {
                                            items.len() - 1
                                        } else {
                                            slash_index - 1
                                        };
                                    }
                                    continue;
                                }
                                KeyCode::Down
                                | KeyCode::Char('n')
                                    if key.code == KeyCode::Down
                                        || key.modifiers.contains(KeyModifiers::CONTROL) =>
                                {
                                    if !items.is_empty() {
                                        slash_index = (slash_index + 1) % items.len();
                                    }
                                    continue;
                                }
                                KeyCode::Tab => {
                                    if let Some(spec) = items.get(slash_index.min(items.len().saturating_sub(1))) {
                                        input = if spec.takes_arg {
                                            format!("{} ", spec.name)
                                        } else {
                                            slash_dismissed = true;
                                            spec.name.to_string()
                                        };
                                        cursor = input.chars().count();
                                        slash_index = 0;
                                    }
                                    continue;
                                }
                                KeyCode::Esc => {
                                    slash_dismissed = true;
                                    continue;
                                }
                                _ => {}
                            }
                        }

                        // 3b. Navigasi `@file` Autocomplete Popup
                        let at_active = if !busy && !popup_active && !at_dismissed {
                            extract_at_query(&input, cursor)
                        } else {
                            None
                        };
                        if let Some((at_start, at_end, ref at_q)) = at_active {
                            let matches = filter_workspace_files(&workspace_files, at_q);
                            match key.code {
                                KeyCode::Up
                                | KeyCode::Char('p')
                                    if key.code == KeyCode::Up
                                        || key.modifiers.contains(KeyModifiers::CONTROL) =>
                                {
                                    if !matches.is_empty() {
                                        at_index = if at_index == 0 {
                                            matches.len() - 1
                                        } else {
                                            at_index - 1
                                        };
                                    }
                                    continue;
                                }
                                KeyCode::Down
                                | KeyCode::Char('n')
                                    if key.code == KeyCode::Down
                                        || key.modifiers.contains(KeyModifiers::CONTROL) =>
                                {
                                    if !matches.is_empty() {
                                        at_index = (at_index + 1) % matches.len();
                                    }
                                    continue;
                                }
                                KeyCode::Tab | KeyCode::Enter if !matches.is_empty() => {
                                    let pick = &matches[at_index.min(matches.len() - 1)];
                                    let replacement = format!("@{pick} ");
                                    replace_char_range(&mut input, at_start, at_end, &replacement);
                                    cursor = at_start + replacement.chars().count();
                                    at_index = 0;
                                    continue;
                                }
                                KeyCode::Esc => {
                                    at_dismissed = true;
                                    continue;
                                }
                                _ => {}
                            }
                        }

                        // 4. Input utama, multi-line, riwayat prompt & shortcut global
                        match key.code {
                            KeyCode::Esc => {
                                if busy {
                                    if let Some(cancel_tx) = active_cancel.take() {
                                        let _ = cancel_tx.send(());
                                        activity.phase = "Menghentikan proses…".to_string();
                                    }
                                } else {
                                    slash_dismissed = true;
                                    at_dismissed = true;
                                }
                            }
                            KeyCode::BackTab | KeyCode::Tab => {
                                mode = if mode == "auto" { "confirm" } else { "auto" };
                                if let Some(sess) = session_slot.as_deref() {
                                    sess.persist_mode(mode);
                                }
                            }
                            KeyCode::PageUp => {
                                scroll_from_bottom = scroll_from_bottom.saturating_add(6);
                            }
                            KeyCode::PageDown => {
                                scroll_from_bottom = scroll_from_bottom.saturating_sub(6);
                            }
                            KeyCode::Up => {
                                if input.contains('\n') && !cursor_on_first_line(&input, cursor) {
                                    cursor = move_cursor_vertical(&input, cursor, -1);
                                } else if !prompt_history.is_empty() {
                                    let next_pos = match history_pos {
                                        None => {
                                            history_draft = input.clone();
                                            prompt_history.len() - 1
                                        }
                                        Some(p) => p.saturating_sub(1),
                                    };
                                    history_pos = Some(next_pos);
                                    input = prompt_history[next_pos].clone();
                                    cursor = input.chars().count();
                                    slash_dismissed = true;
                                    at_dismissed = true;
                                }
                            }
                            KeyCode::Down => {
                                if input.contains('\n') && !cursor_on_last_line(&input, cursor) {
                                    cursor = move_cursor_vertical(&input, cursor, 1);
                                } else if let Some(pos) = history_pos {
                                    if pos + 1 < prompt_history.len() {
                                        let next_pos = pos + 1;
                                        history_pos = Some(next_pos);
                                        input = prompt_history[next_pos].clone();
                                    } else {
                                        history_pos = None;
                                        input = std::mem::take(&mut history_draft);
                                    }
                                    cursor = input.chars().count();
                                    slash_dismissed = true;
                                    at_dismissed = true;
                                }
                            }
                            KeyCode::Left => {
                                cursor = cursor.saturating_sub(1);
                            }
                            KeyCode::Right => {
                                let len = input.chars().count();
                                if cursor < len {
                                    cursor += 1;
                                }
                            }
                            KeyCode::Home => {
                                cursor = line_start_cursor(&input, cursor);
                            }
                            KeyCode::End => {
                                cursor = line_end_cursor(&input, cursor);
                            }
                            KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                cursor = line_start_cursor(&input, cursor);
                            }
                            KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                cursor = line_end_cursor(&input, cursor);
                            }
                            KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                insert_char_at(&mut input, &mut cursor, '\n');
                                history_pos = None;
                                slash_dismissed = true;
                                at_dismissed = false;
                            }
                            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                input.clear();
                                cursor = 0;
                                history_pos = None;
                                slash_index = 0;
                                slash_dismissed = false;
                                at_index = 0;
                                at_dismissed = false;
                            }
                            KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                delete_prev_word(&mut input, &mut cursor);
                                history_pos = None;
                                slash_index = 0;
                                slash_dismissed = false;
                                at_index = 0;
                                at_dismissed = false;
                            }
                            KeyCode::Backspace => {
                                if backspace_at(&mut input, &mut cursor) {
                                    history_pos = None;
                                    slash_index = 0;
                                    slash_dismissed = false;
                                    at_index = 0;
                                    at_dismissed = false;
                                }
                            }
                            KeyCode::Delete => {
                                if delete_at(&mut input, &mut cursor) {
                                    history_pos = None;
                                    slash_index = 0;
                                    slash_dismissed = false;
                                    at_index = 0;
                                    at_dismissed = false;
                                }
                            }
                            KeyCode::Enter
                                if key.modifiers.contains(KeyModifiers::SHIFT)
                                    || key.modifiers.contains(KeyModifiers::ALT) =>
                            {
                                insert_char_at(&mut input, &mut cursor, '\n');
                                history_pos = None;
                                slash_dismissed = true;
                                at_dismissed = false;
                            }
                            KeyCode::Enter => {
                                let mut text = input.trim().to_string();
                                if popup_active {
                                    let items = filter_slash_commands(&input);
                                    if !items.is_empty() {
                                        let idx = slash_index.min(items.len() - 1);
                                        text = items[idx].name.to_string();
                                    }
                                }
                                if text.is_empty() {
                                    continue;
                                }
                                if matches!(text.as_str(), "/exit" | "/quit" | "/q") {
                                    should_quit = true;
                                    continue;
                                }
                                if busy {
                                    continue;
                                }
                                // Simpan ke prompt history (kecuali /quit)
                                if prompt_history.last().map(|s| s.as_str()) != Some(text.as_str()) {
                                    prompt_history.push(text.clone());
                                }
                                if let Some(sess) = session_slot.as_deref() {
                                    sess.ports.config.append_history(&text);
                                }
                                history_pos = None;
                                history_draft.clear();

                                input.clear();
                                cursor = 0;
                                slash_index = 0;
                                slash_dismissed = false;
                                at_index = 0;
                                at_dismissed = false;
                                scroll_from_bottom = 0;

                                let Some(mut sess) = session_slot.take() else { continue; };

                                if text.starts_with('/') && !text.contains('\n') {
                                    let cmd_token = text.split_whitespace().next().unwrap_or("");
                                    if is_known_slash_command(cmd_token) {
                                        busy = true;
                                        busy_started = Some(Instant::now());
                                        activity = ActivityState {
                                            phase: format!("Menjalankan {cmd_token}…"),
                                            ..Default::default()
                                        };
                                        let tx = bg_tx.clone();
                                        let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
                                        active_cancel = Some(cancel_tx);
                                        active_task = Some(tokio::spawn(async move {
                                            let action = tokio::select! {
                                                biased;
                                                _ = cancel_rx => SlashAction::Message {
                                                    output: "⏹ Perintah dibatalkan (Esc)".to_string(),
                                                    tone: Tone::Warn,
                                                },
                                                act = dispatch_slash_command(&mut sess, &text, Surface::Tui) => act,
                                            };
                                            let _ = tx.send(BgMessage::SlashDone {
                                                session: sess,
                                                action,
                                            });
                                        }));
                                        continue;
                                    }
                                }

                                blocks.push(RenderBlock::User { text: text.clone() });
                                busy = true;
                                busy_started = Some(Instant::now());
                                activity = ActivityState {
                                    phase: "Menyiapkan konteks…".to_string(),
                                    round: 1,
                                    max_rounds: 25,
                                    ..Default::default()
                                };
                                let tx = bg_tx.clone();
                                let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
                                active_cancel = Some(cancel_tx);
                                active_task = Some(tokio::spawn(async move {
                                    let tx_confirm = tx.clone();
                                    let mut confirm = |q: String| {
                                        let txc = tx_confirm.clone();
                                        Box::pin(async move {
                                            let (rtx, rrx) = oneshot::channel();
                                            if txc
                                                .send(BgMessage::ConfirmRequest {
                                                    question: q,
                                                    reply: rtx,
                                                })
                                                .is_err()
                                            {
                                                return false;
                                            }
                                            rrx.await.unwrap_or(false)
                                        }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>
                                    };
                                    let tx_ev = tx.clone();
                                    let mut on_ev = |ev: TurnEvent| {
                                        let _ = tx_ev.send(BgMessage::TurnEv(ev));
                                    };
                                    let (error, cancelled) = {
                                        let turn_fut = run_turn(
                                            &mut sess,
                                            &text,
                                            stream,
                                            true,
                                            &mut confirm,
                                            &mut on_ev,
                                        );
                                        tokio::select! {
                                            biased;
                                            _ = cancel_rx => (None, true),
                                            res = turn_fut => (res.err().map(|e| e.to_string()), false),
                                        }
                                    };
                                    if cancelled {
                                        rollback_failed_turn(&mut sess.messages);
                                        if let Some(cp) = sess.checkpoints.as_mut() {
                                            cp.commit_turn();
                                        }
                                    }
                                    let _ = tx.send(BgMessage::TurnDone {
                                        session: sess,
                                        error,
                                        cancelled,
                                    });
                                }));
                            }
                            KeyCode::Char(ch)
                                if !key.modifiers.contains(KeyModifiers::CONTROL)
                                    && !key.modifiers.contains(KeyModifiers::ALT) =>
                            {
                                insert_char_at(&mut input, &mut cursor, ch);
                                history_pos = None;
                                slash_index = 0;
                                slash_dismissed = false;
                                at_index = 0;
                                at_dismissed = false;
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if let Some(handle) = active_task.take() {
        handle.abort();
    }
    if let Some(mut sess) = session_slot.take() {
        if !did_reset {
            let turns = sess.messages.iter().filter(|m| m.role == "user").count();
            if turns > 0 {
                sess.save(true);
            }
            exit_summary = build_exit_summary(&sess);
        }
        sess.close();
    }
    drop(terminal);
    drop(guard);
    if did_reset {
        println!("\n\x1b[32m✓ Reset total selesai\x1b[0m — konfigurasi, sesi, checkpoint, dan riwayat dihapus.");
        println!("Jalankan \x1b[1;36mferox\x1b[0m untuk memulai ulang dari Setup Awal.");
    } else {
        print_exit_session_summary(&exit_summary, false);
    }
    Ok(())
}

enum PickerAction {
    KeepOpen,
    Cancelled,
    Selected(String),
}

fn handle_list_picker_key(key: KeyEvent, picker: &mut ListPickerState) -> PickerAction {
    let filtered_len = picker.filtered().len();
    match key.code {
        KeyCode::Esc => PickerAction::Cancelled,
        KeyCode::Up => {
            if filtered_len > 0 {
                picker.index = if picker.index == 0 {
                    filtered_len - 1
                } else {
                    picker.index - 1
                };
            }
            PickerAction::KeepOpen
        }
        KeyCode::Down => {
            if filtered_len > 0 {
                picker.index = (picker.index + 1) % filtered_len;
            }
            PickerAction::KeepOpen
        }
        KeyCode::PageUp => {
            picker.index = picker.index.saturating_sub(10);
            PickerAction::KeepOpen
        }
        KeyCode::PageDown => {
            if filtered_len > 0 {
                picker.index = (picker.index + 10).min(filtered_len - 1);
            }
            PickerAction::KeepOpen
        }
        KeyCode::Home => {
            picker.index = 0;
            PickerAction::KeepOpen
        }
        KeyCode::End => {
            if filtered_len > 0 {
                picker.index = filtered_len - 1;
            }
            PickerAction::KeepOpen
        }
        KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            picker.index = picker.index.saturating_sub(1);
            PickerAction::KeepOpen
        }
        KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if filtered_len > 0 {
                picker.index = (picker.index + 1).min(filtered_len - 1);
            }
            PickerAction::KeepOpen
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            picker.filter.clear();
            picker.index = 0;
            PickerAction::KeepOpen
        }
        KeyCode::Backspace => {
            picker.filter.pop();
            picker.index = 0;
            PickerAction::KeepOpen
        }
        KeyCode::Enter => {
            let filtered = picker.filtered();
            let chosen = if !filtered.is_empty() {
                let idx = picker.index.min(filtered.len() - 1);
                Some(filtered[idx].id.clone())
            } else if picker.allow_literal {
                let f = picker.filter.trim();
                if f.is_empty() {
                    None
                } else if let Ok(n) = f.parse::<usize>() {
                    if n.to_string() == f && n >= 1 && n <= picker.items.len() {
                        Some(picker.items[n - 1].id.clone())
                    } else {
                        Some(f.to_string())
                    }
                } else {
                    Some(f.to_string())
                }
            } else {
                None
            };
            match chosen {
                Some(id) => PickerAction::Selected(id),
                None => PickerAction::Cancelled,
            }
        }
        KeyCode::Char(ch)
            if !key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT) =>
        {
            picker.filter.push(ch);
            picker.index = 0;
            PickerAction::KeepOpen
        }
        _ => PickerAction::KeepOpen,
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_picker_selection(
    kind: PickerKind,
    chosen_id: &str,
    client: &dyn LlmPort,
    session_opt: Option<&mut AgentSession>,
    blocks: &mut Vec<RenderBlock>,
    meta: &mut DashboardMeta,
    exit_summary: &mut crate::interfaces::ExitSessionSummary,
    footer_usage: &mut String,
) {
    match kind {
        PickerKind::Model => {
            client.set_model(chosen_id.to_string());
            if let Some(sess) = session_opt {
                sess.persist_model(chosen_id);
                *meta = collect_meta(sess);
            }
            blocks.push(RenderBlock::Assistant {
                text: format!("model diganti → {chosen_id} (tersimpan)"),
            });
        }
        PickerKind::Resume => {
            if let Some(sess) = session_opt {
                let res = sess.resume(chosen_id);
                if res.ok {
                    *blocks = messages_to_blocks(&sess.messages);
                    blocks.push(RenderBlock::Assistant {
                        text: format!("sesi dimuat: {} ({} turn)", res.id, res.turns),
                    });
                    *meta = collect_meta(sess);
                    *exit_summary = build_exit_summary(sess);
                    *footer_usage = sess.usage.format_footer(&sess.messages);
                } else {
                    blocks.push(RenderBlock::Assistant { text: res.reason });
                }
            }
        }
        PickerKind::Undo => {
            if let Some(sess) = session_opt {
                let res = sess.undo(Some(chosen_id));
                if res.ok {
                    let out = sess
                        .checkpoints
                        .as_deref()
                        .map(|c| c.format_undo_result(&res, &sess.cwd))
                        .unwrap_or_else(|| "undo berhasil".to_string());
                    *blocks = messages_to_blocks(&sess.messages);
                    blocks.push(RenderBlock::Assistant { text: out });
                    *meta = collect_meta(sess);
                    *exit_summary = build_exit_summary(sess);
                    *footer_usage = sess.usage.format_footer(&sess.messages);
                } else {
                    blocks.push(RenderBlock::Assistant { text: res.reason });
                }
            }
        }
        PickerKind::Skill => {
            if let Some(sess) = session_opt {
                match sess.toggle_skill(chosen_id) {
                    Some(true) => {
                        *meta = collect_meta(sess);
                        blocks.push(RenderBlock::Assistant {
                            text: format!(
                                "★ Skill **{chosen_id}** AKTIF untuk sesi ini!\nKetik instruksimu sekarang — agent otomatis menjalankan playbook `{chosen_id}`.\n*(Pilih ulang di `/skills` atau ketik `/skills off` untuk menonaktifkan · `/skills show {chosen_id}` untuk baca isinya)*"
                            ),
                        });
                    }
                    Some(false) => {
                        *meta = collect_meta(sess);
                        blocks.push(RenderBlock::Assistant {
                            text: format!("○ Skill **{chosen_id}** dinonaktifkan dari sesi ini."),
                        });
                    }
                    None => {
                        blocks.push(RenderBlock::Assistant {
                            text: format!("skill \"{chosen_id}\" tidak ditemukan"),
                        });
                    }
                }
            }
        }
        PickerKind::SkillInstall => {}
    }
}

/// Ekstrak token `@query` yang sedang diketik tepat sebelum posisi `cursor` (char index).
fn extract_at_query(input: &str, cursor: usize) -> Option<(usize, usize, String)> {
    let chars: Vec<char> = input.chars().collect();
    let cur = cursor.min(chars.len());
    let mut start = cur;
    while start > 0 && !chars[start - 1].is_whitespace() {
        start -= 1;
    }
    if start < cur && chars[start] == '@' {
        let q: String = chars[start + 1..cur].iter().collect();
        return Some((start, cur, q));
    }
    None
}

fn filter_workspace_files(files: &[String], query: &str) -> Vec<String> {
    if query.is_empty() {
        return files.iter().take(30).cloned().collect();
    }
    let q = query.to_lowercase();
    let mut prefix: Vec<String> = Vec::new();
    let mut contains: Vec<String> = Vec::new();
    for f in files {
        let lower = f.to_lowercase();
        let base = lower.rsplit('/').next().unwrap_or(&lower);
        if base.starts_with(&q) || lower.starts_with(&q) {
            prefix.push(f.clone());
        } else if lower.contains(&q) {
            contains.push(f.clone());
        }
        if prefix.len() + contains.len() >= 40 {
            break;
        }
    }
    prefix.extend(contains);
    prefix.truncate(30);
    prefix
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn insert_char_at(s: &mut String, cursor: &mut usize, ch: char) {
    let byte_idx = char_to_byte_idx(s, *cursor);
    s.insert(byte_idx, ch);
    *cursor += 1;
}

fn insert_str_at(s: &mut String, cursor: &mut usize, text: &str) {
    let byte_idx = char_to_byte_idx(s, *cursor);
    s.insert_str(byte_idx, text);
    *cursor += text.chars().count();
}

fn replace_char_range(s: &mut String, start_char: usize, end_char: usize, replacement: &str) {
    let start_b = char_to_byte_idx(s, start_char);
    let end_b = char_to_byte_idx(s, end_char);
    s.replace_range(start_b..end_b, replacement);
}

fn backspace_at(s: &mut String, cursor: &mut usize) -> bool {
    if *cursor == 0 {
        return false;
    }
    let start = char_to_byte_idx(s, *cursor - 1);
    let end = char_to_byte_idx(s, *cursor);
    s.drain(start..end);
    *cursor -= 1;
    true
}

fn delete_at(s: &mut String, cursor: &mut usize) -> bool {
    let len = s.chars().count();
    if *cursor >= len {
        return false;
    }
    let start = char_to_byte_idx(s, *cursor);
    let end = char_to_byte_idx(s, *cursor + 1);
    s.drain(start..end);
    true
}

fn delete_prev_word(s: &mut String, cursor: &mut usize) {
    if *cursor == 0 {
        return;
    }
    let chars: Vec<char> = s.chars().collect();
    let mut new_cur = *cursor;
    while new_cur > 0 && chars[new_cur - 1].is_whitespace() {
        new_cur -= 1;
    }
    while new_cur > 0 && !chars[new_cur - 1].is_whitespace() {
        new_cur -= 1;
    }
    let start = char_to_byte_idx(s, new_cur);
    let end = char_to_byte_idx(s, *cursor);
    s.drain(start..end);
    *cursor = new_cur;
}

fn line_start_cursor(s: &str, cursor: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let mut pos = cursor.min(chars.len());
    while pos > 0 && chars[pos - 1] != '\n' {
        pos -= 1;
    }
    pos
}

fn line_end_cursor(s: &str, cursor: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let mut pos = cursor.min(chars.len());
    while pos < chars.len() && chars[pos] != '\n' {
        pos += 1;
    }
    pos
}

fn cursor_on_first_line(s: &str, cursor: usize) -> bool {
    !s.chars().take(cursor).any(|c| c == '\n')
}

fn cursor_on_last_line(s: &str, cursor: usize) -> bool {
    !s.chars().skip(cursor).any(|c| c == '\n')
}

fn move_cursor_vertical(s: &str, cursor: usize, delta: isize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let cur = cursor.min(chars.len());
    let mut line_starts = vec![0usize];
    for (i, &c) in chars.iter().enumerate() {
        if c == '\n' {
            line_starts.push(i + 1);
        }
    }
    let mut row = 0usize;
    for (r, &st) in line_starts.iter().enumerate() {
        if st <= cur {
            row = r;
        }
    }
    let col = cur - line_starts[row];
    let target_row = (row as isize + delta).clamp(0, line_starts.len() as isize - 1) as usize;
    let target_start = line_starts[target_row];
    let target_end = if target_row + 1 < line_starts.len() {
        line_starts[target_row + 1] - 1
    } else {
        chars.len()
    };
    (target_start + col).min(target_end)
}

fn trim_tail_chars(s: &mut String, max_chars: usize) {
    let count = s.chars().count();
    if count > max_chars {
        let drop_n = count - max_chars;
        if let Some((byte_idx, _)) = s.char_indices().nth(drop_n) {
            s.drain(..byte_idx);
        }
    }
}
