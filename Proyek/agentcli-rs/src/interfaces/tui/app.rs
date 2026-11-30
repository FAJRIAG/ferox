//! Interface TUI — controller async berbasis `ratatui` + `crossterm`.
//!
//! Fitur penuh:
//!   - Welcome hero dashboard & top status bar persisten
//!   - Interactive Slash Command Popup saat mengetik `/` (`↑`/`↓`, `Tab`, `Enter`, `Esc`)
//!   - Live ActivityPanel (spinner + fase + ronde + elapsed timer + live reasoning + live run_bash stdout)
//!   - StreamingBlock untuk jawaban live
//!   - Interactive ModelPicker (`↑`/`↓`, filter live, nomor, ID literal, `Esc`)
//!   - Interactive ConfirmDialog (`y`/`n`/`Esc`) + mode `auto`/`confirm` (`Shift+Tab`)
//!   - Input box dengan navigasi kursor penuh (`←`/`→`/`Home`/`End`/`Ctrl+A`/`Ctrl+E`/`Ctrl+U`/`Ctrl+W`)
//!   - Scroll riwayat (`PgUp`/`PgDn`)
//!   - Keluar bersih kapan saja: `/quit`, `/exit`, `/q`, `Ctrl+C`, `Ctrl+D` (input kosong) + RAII terminal guard

use crate::application::agent_session::AgentSession;
use crate::application::run_turn::run_turn;
use crate::application::slash_commands::{
    dispatch_slash_command, filter_slash_commands, is_known_slash_command, SlashAction, Surface,
    Tone,
};
use crate::domain::conversation::message::{
    messages_to_blocks, rollback_failed_turn, RenderBlock,
};
use crate::domain::ports::{LlmPort, TurnEvent};
use crate::interfaces::cli::container::create_agent_session;
use crate::interfaces::tui::ui::{
    render_ui, ActivityState, DashboardMeta, ModelPickerState, SlashPopupSnapshot, UiSnapshot,
};
use crate::interfaces::{build_exit_summary, print_exit_session_summary};
use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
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

const BUILTIN_TOOL_COUNT: usize = 10;

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        execute!(io::stdout(), EnterAlternateScreen)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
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
}

fn provider_host(base_url: &str) -> String {
    Url::parse(base_url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_else(|| base_url.to_string())
}

fn collect_meta(session: &AgentSession) -> DashboardMeta {
    let cwd_str = session.cwd.to_string_lossy();
    let total_tools = session.all_tools().len();
    let skills = session.ports.skills.discover(&session.cwd);
    let saved = session.ports.sessions.list(Some(&cwd_str), 20);
    let recent_preview = saved
        .first()
        .map(|s| s.preview.clone())
        .filter(|p| !p.trim().is_empty());
    DashboardMeta {
        session_id: session.id.clone(),
        builtin_tools: BUILTIN_TOOL_COUNT,
        mcp_tools: total_tools.saturating_sub(BUILTIN_TOOL_COUNT),
        skill_count: skills.len(),
        saved_sessions: saved.len(),
        recent_session_preview: recent_preview,
    }
}

pub async fn run_tui(
    client: Arc<dyn LlmPort>,
    cwd: PathBuf,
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

    let mut meta = collect_meta(&session);
    let mut exit_summary = build_exit_summary(&session);
    let mut footer_usage = session.usage.format_footer(&session.messages);

    let guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let host = provider_host(client.base_url());
    let cwd_str = cwd.to_string_lossy().into_owned();
    let version = env!("CARGO_PKG_VERSION");

    let mut session_slot: Option<Box<AgentSession>> = Some(Box::new(session));
    let mut active_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut active_cancel: Option<oneshot::Sender<()>> = None;
    let (bg_tx, mut bg_rx) = mpsc::unbounded_channel::<BgMessage>();

    let mut input = initial_prompt.unwrap_or_default();
    let mut cursor: usize = input.chars().count();
    let mut mode = "auto";
    let mut current_sandbox = sandbox;
    let mut busy = false;
    let mut busy_started: Option<Instant> = None;
    let mut spinner_tick: usize = 0;
    let mut activity = ActivityState::default();
    let mut pending_confirm: Option<(String, oneshot::Sender<bool>)> = None;
    let mut model_picker: Option<ModelPickerState> = None;
    let mut slash_index: usize = 0;
    let mut slash_dismissed = false;
    let mut scroll_from_bottom: u16 = 0;

    let mut events = EventStream::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(80));
    let mut should_quit = false;

    while !should_quit {
        let elapsed_ms = busy_started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        let model_now = client.model();

        let slash_open = !busy
            && pending_confirm.is_none()
            && model_picker.is_none()
            && !slash_dismissed
            && input.starts_with('/')
            && !input.contains(' ');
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
            model_picker: model_picker.as_ref(),
            slash_popup,
            input: &input,
            cursor,
            scroll_from_bottom,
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
                                    text: format!("stopped after {max} tool rounds"),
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
                                SlashAction::ResumePrompt { output, .. }
                                | SlashAction::Message { output, .. } => {
                                    blocks.push(RenderBlock::Assistant { text: output });
                                    scroll_from_bottom = 0;
                                    session_slot = Some(session);
                                }
                                SlashAction::NotHandled => {
                                    session_slot = Some(session);
                                }
                            }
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
                            match result {
                                Ok(models) => {
                                    if !arg.is_empty() && (models.iter().any(|m| m == &arg) || models.is_empty()) {
                                        client.set_model(arg.clone());
                                        blocks.push(RenderBlock::Assistant {
                                            text: format!("model diganti → {arg}"),
                                        });
                                    } else if models.is_empty() {
                                        blocks.push(RenderBlock::Assistant {
                                            text: "tidak ada model yang cocok".to_string(),
                                        });
                                    } else {
                                        model_picker = Some(ModelPickerState {
                                            models,
                                            filter: String::new(),
                                            index: 0,
                                        });
                                    }
                                }
                                Err(err) => {
                                    if !arg.is_empty() {
                                        client.set_model(arg.clone());
                                        blocks.push(RenderBlock::Assistant {
                                            text: format!("model diganti → {arg}"),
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
                if let Event::Key(key) = ev {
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

                    // 2. Overlay ModelPicker aktif
                    if let Some(mut picker) = model_picker.take() {
                        if handle_picker_key(key, &mut picker, client.as_ref(), &mut blocks) {
                            model_picker = Some(picker);
                        }
                        continue;
                    }

                    // 3. Navigasi Slash Command Popup saat aktif
                    let popup_active = !busy
                        && !slash_dismissed
                        && input.starts_with('/')
                        && !input.contains(' ');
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

                    // 4. Input utama & shortcut global
                    match key.code {
                        KeyCode::Esc => {
                            if busy {
                                if let Some(cancel_tx) = active_cancel.take() {
                                    let _ = cancel_tx.send(());
                                    activity.phase = "Menghentikan proses…".to_string();
                                }
                            } else {
                                slash_dismissed = true;
                            }
                        }
                        KeyCode::BackTab | KeyCode::Tab => {
                            mode = if mode == "auto" { "confirm" } else { "auto" };
                        }
                        KeyCode::PageUp => {
                            scroll_from_bottom = scroll_from_bottom.saturating_add(6);
                        }
                        KeyCode::PageDown => {
                            scroll_from_bottom = scroll_from_bottom.saturating_sub(6);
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
                            cursor = 0;
                        }
                        KeyCode::End => {
                            cursor = input.chars().count();
                        }
                        KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            cursor = 0;
                        }
                        KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            cursor = input.chars().count();
                        }
                        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            input.clear();
                            cursor = 0;
                            slash_index = 0;
                            slash_dismissed = false;
                        }
                        KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            delete_prev_word(&mut input, &mut cursor);
                            slash_index = 0;
                            slash_dismissed = false;
                        }
                        KeyCode::Backspace => {
                            if backspace_at(&mut input, &mut cursor) {
                                slash_index = 0;
                                slash_dismissed = false;
                            }
                        }
                        KeyCode::Delete => {
                            if delete_at(&mut input, &mut cursor) {
                                slash_index = 0;
                                slash_dismissed = false;
                            }
                        }
                        KeyCode::Enter => {
                            // Jika slash popup aktif & ada item terpilih, langsung gunakan perintah terpilih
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
                            // `/quit`, `/exit`, `/q` selalu bekerja bahkan saat agent sibuk
                            if matches!(text.as_str(), "/exit" | "/quit" | "/q") {
                                should_quit = true;
                                continue;
                            }
                            if busy {
                                continue;
                            }
                            input.clear();
                            cursor = 0;
                            slash_index = 0;
                            slash_dismissed = false;
                            scroll_from_bottom = 0;

                            let Some(mut sess) = session_slot.take() else { continue; };

                            if text.starts_with('/') {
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
                            slash_index = 0;
                            slash_dismissed = false;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    if let Some(handle) = active_task.take() {
        handle.abort();
    }
    if let Some(mut sess) = session_slot.take() {
        let turns = sess.messages.iter().filter(|m| m.role == "user").count();
        if turns > 0 {
            sess.save(true);
        }
        exit_summary = build_exit_summary(&sess);
        sess.close();
    }
    // Keluar dari alternate screen & raw mode terlebih dahulu agar ringkasan sesi
    // tetap tampil rapi di terminal utama setelah /q atau Ctrl+C.
    drop(terminal);
    drop(guard);
    print_exit_session_summary(&exit_summary, false);
    Ok(())
}

/// Mengembalikan `true` jika picker masih tetap terbuka, `false` jika ditutup.
fn handle_picker_key(
    key: KeyEvent,
    picker: &mut ModelPickerState,
    client: &dyn LlmPort,
    blocks: &mut Vec<RenderBlock>,
) -> bool {
    let filtered_len = picker.filtered().len();
    match key.code {
        KeyCode::Esc => {
            blocks.push(RenderBlock::Assistant {
                text: "pemilihan model dibatalkan".to_string(),
            });
            false
        }
        KeyCode::Up => {
            picker.index = picker.index.saturating_sub(1);
            true
        }
        KeyCode::Down => {
            if filtered_len > 0 {
                picker.index = (picker.index + 1).min(filtered_len - 1);
            }
            true
        }
        KeyCode::Backspace => {
            picker.filter.pop();
            picker.index = 0;
            true
        }
        KeyCode::Enter => {
            let filtered = picker.filtered();
            let chosen = if !filtered.is_empty() {
                let idx = picker.index.min(filtered.len() - 1);
                Some(filtered[idx].clone())
            } else {
                let f = picker.filter.trim();
                if f.is_empty() {
                    None
                } else if let Ok(n) = f.parse::<usize>() {
                    if n.to_string() == f && n >= 1 && n <= picker.models.len() {
                        Some(picker.models[n - 1].clone())
                    } else {
                        Some(f.to_string())
                    }
                } else {
                    Some(f.to_string())
                }
            };
            if let Some(m) = chosen {
                client.set_model(m.clone());
                blocks.push(RenderBlock::Assistant {
                    text: format!("model diganti → {m}"),
                });
            }
            false
        }
        KeyCode::Char(ch)
            if !key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT) =>
        {
            picker.filter.push(ch);
            picker.index = 0;
            true
        }
        _ => true,
    }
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

fn trim_tail_chars(s: &mut String, max_chars: usize) {
    let count = s.chars().count();
    if count > max_chars {
        let drop_n = count - max_chars;
        if let Some((byte_idx, _)) = s.char_indices().nth(drop_n) {
            s.drain(..byte_idx);
        }
    }
}
