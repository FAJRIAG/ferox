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

use crate::application::agent_session::{AgentSession, SessionPorts};
use crate::application::run_turn::run_turn;
use crate::application::slash_commands::{
    dispatch_slash_command, filter_slash_commands, is_known_slash_command, SlashAction, Surface,
};
use crate::application::subagent::{run_readonly_subagent, run_worker_subagent};
use crate::application::tool_registry::{builtin_tool_defs, ToolAdapters};
use crate::domain::conversation::message::{
    is_tool_error_output, messages_to_blocks, rollback_turn_to, ChatMessage, RenderBlock,
};
use crate::domain::conversation::usage::{context_pressure, format_token_count, UsageRecord};
use crate::domain::policy::security::{PermissionMode, PermissionRules};
use crate::domain::ports::{
    BackgroundSubagentInfo, BackgroundSubagentRequest, BackgroundSubagentSpawner, LlmPort,
    PendingResume, SharedCheckpoints, TurnEvent,
};
use crate::interfaces::cli::container::create_agent_session;
use crate::interfaces::tui::ui::{
    expand_word_at, extract_selected_text, render_ui_cached, short_model, ActivityState,
    ChatViewport, DashboardMeta, FilePopupSnapshot, HistoryCache, HistoryRow, ListPickerState,
    PickerItem, PickerKind, SlashPopupSnapshot, SubagentMonitorState, SubagentStatus, TextPos,
    TextSelection, UiSnapshot,
};
use crate::interfaces::{
    build_exit_summary, copy_to_clipboard, encode_osc52_copy, normalize_pasted_text,
    paste_from_clipboard, print_exit_session_summary,
};
use anyhow::Result;
use chrono::DateTime;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures_util::{FutureExt, StreamExt};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use url::Url;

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
    BackgroundSubagentDone {
        id: usize,
        epoch: u64,
        role: String,
        task: String,
        result: String,
        usage: UsageRecord,
        cancelled: bool,
    },
}

struct RunningBgEntry {
    info: BackgroundSubagentInfo,
    cancel: Option<oneshot::Sender<()>>,
}

/// Mode TUI mengikuti mode izin sesi (sumber kebenaran: sesi — diubah via `/mode` / Shift+Tab).
fn mode_from_session(sess: &AgentSession) -> String {
    sess.permission_mode.as_str().to_string()
}

struct TuiBgSubagentSpawner {
    tx: mpsc::UnboundedSender<BgMessage>,
    client: Arc<dyn LlmPort>,
    ports: SessionPorts,
    permissions: Arc<Mutex<PermissionRules>>,    /// Checkpoint store sesi induk — BG worker melaporkan setiap tulisan
    /// file-nya agar tetap dapat dipulihkan via `/undo`.
    checkpoints: Option<SharedCheckpoints>,
    next_id: Arc<AtomicUsize>,
    epoch: Arc<AtomicU64>,
    running: Arc<Mutex<HashMap<usize, RunningBgEntry>>>,
}

impl TuiBgSubagentSpawner {
    fn current_epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    fn bump_epoch(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn update_permissions(&self, perms: PermissionRules) {
        if let Ok(mut guard) = self.permissions.lock() {
            *guard = perms;
        }
    }

    fn mark_stopped_in_ui(subagents: &mut [SubagentStatus], ids: &[usize], label: &str) {
        for id in ids {
            if let Some(slot) = subagents.iter_mut().find(|s| s.id == *id) {
                if !slot.done {
                    slot.done = true;
                    slot.error = true;
                    slot.status = label.to_string();
                    slot.logs.push(format!("⏹ {label}"));
                }
            }
        }
    }
}

impl BackgroundSubagentSpawner for TuiBgSubagentSpawner {
    fn list_running(&self) -> Vec<BackgroundSubagentInfo> {
        let Ok(map) = self.running.lock() else {
            return Vec::new();
        };
        let mut items: Vec<BackgroundSubagentInfo> =
            map.values().map(|e| e.info.clone()).collect();
        items.sort_by_key(|i| i.id);
        items
    }

    fn stop(&self, target_id: Option<usize>) -> Result<Vec<usize>, String> {
        let mut drained: Vec<RunningBgEntry> = Vec::new();
        {
            let mut map = self
                .running
                .lock()
                .map_err(|_| "lock background subagent gagal".to_string())?;
            if let Some(raw_id) = target_id {
                let resolved = if map.contains_key(&raw_id) {
                    Some(raw_id)
                } else if raw_id < 100 && map.contains_key(&(100 + raw_id)) {
                    Some(100 + raw_id)
                } else {
                    None
                };
                if let Some(key) = resolved {
                    if let Some(entry) = map.remove(&key) {
                        drained.push(entry);
                    }
                }
            } else {
                let keys: Vec<usize> = map.keys().copied().collect();
                for k in keys {
                    if let Some(entry) = map.remove(&k) {
                        drained.push(entry);
                    }
                }
            }
        }
        drained.sort_by_key(|e| e.info.id);
        let mut ids = Vec::with_capacity(drained.len());
        for mut entry in drained {
            ids.push(entry.info.id);
            if let Some(cancel) = entry.cancel.take() {
                let _ = cancel.send(());
            }
            let _ = self.tx.send(BgMessage::TurnEv(TurnEvent::SubagentProgress {
                id: entry.info.id,
                role: entry.info.role,
                task: entry.info.task,
                round: 0,
                status: "dihentikan".to_string(),
                detail: Some("⏹ dihentikan atas permintaan".to_string()),
                done: true,
                error: true,
            }));
        }
        Ok(ids)
    }

    fn spawn(&self, req: BackgroundSubagentRequest) -> Result<usize, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let my_epoch = self.current_epoch();
        let tx = self.tx.clone();
        let client = Arc::clone(&self.client);
        let ports = self.ports.clone();
        let cp_shared = self.checkpoints.clone();
        let permissions = self
            .permissions
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();
        let role = req.role.clone();
        let task_short: String = req.task.chars().take(44).collect();
        let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
        if let Ok(mut map) = self.running.lock() {
            map.insert(
                id,
                RunningBgEntry {
                    info: BackgroundSubagentInfo {
                        id,
                        role: role.clone(),
                        task: task_short.clone(),
                    },
                    cancel: Some(cancel_tx),
                },
            );
        }
        let running_done = Arc::clone(&self.running);
        let epoch_ref = Arc::clone(&self.epoch);
        let _ = tx.send(BgMessage::TurnEv(TurnEvent::SubagentProgress {
            id,
            role: role.clone(),
            task: task_short.clone(),
            round: 0,
            status: "memulai background…".to_string(),
            detail: Some("▶ subagent background dimulai".to_string()),
            done: false,
            error: false,
        }));

        tokio::spawn(async move {
            let mut args = json!({
                "role": req.role,
                "task": req.task,
            });
            if let Some(ref sk) = req.skill {
                args["skill"] = json!(sk);
            }
            // delegate_task: subagent background bisa berjalan di provider/model lain.
            let client = if req.provider.is_some() || req.model.is_some() {
                match ports.llm_factory.create(req.provider.clone(), req.model.clone()).await {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = tx.send(BgMessage::TurnEv(TurnEvent::SubagentProgress {
                            id,
                            role: role.clone(),
                            task: task_short.clone(),
                            round: 0,
                            status: format!("gagal: {e}"),
                            detail: Some(format!("r0 ✗ gagal: {e}")),
                            done: true,
                            error: true,
                        }));
                        if let Ok(mut map) = running_done.lock() {
                            map.remove(&id);
                        }
                        return;
                    }
                }
            } else {
                client
            };
            let adapters = ToolAdapters {
                fs: ports.fs_tools.as_ref(),
                shell: ports.shell.as_ref(),
                skills: ports.skills.as_ref(),
                web: ports.web.as_ref(),
                mcp: None,
            };
            let tx_prog = tx.clone();
            let epoch_cb = Arc::clone(&epoch_ref);
            let role_cb = role.clone();
            let task_cb = task_short.clone();
            let sub_cb = |s_round: usize, status: &str, detail: Option<&str>, done: bool, error: bool| {
                if epoch_cb.load(Ordering::Acquire) != my_epoch {
                    return;
                }
                let _ = tx_prog.send(BgMessage::TurnEv(TurnEvent::SubagentProgress {
                    id,
                    role: role_cb.clone(),
                    task: task_cb.clone(),
                    round: s_round,
                    status: status.to_string(),
                    detail: detail.map(|s| s.to_string()),
                    done,
                    error,
                }));
            };
            let role_run = role.clone();
            let mode_run = req.mode;
            let run_fut = async {
                if matches!(role_run.as_str(), "explorer" | "reviewer") {
                    run_readonly_subagent(
                        &args,
                        &req.cwd,
                        client.as_ref(),
                        ports.project_context.as_ref(),
                        &adapters,
                        mode_run,
                        Some(&sub_cb),
                    )
                    .await
                } else {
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
                    // Checkpoint milik turn induk (shared Arc<Mutex>, di-clone
                    // sebelum spawn) — file yang ditulis BG worker tetap
                    // ter-snapshot & dapat dipulihkan via /undo.
                    // Catatan: hanya berlaku selama draft turn induk masih terbuka.
                    let mut before_write = move |p: &std::path::Path| {
                        if let Some(cp) = cp_shared.as_ref() {
                            if let Ok(mut cp) = cp.lock() {
                                cp.capture_file(p);
                            }
                        }
                    };
                    run_worker_subagent(
                        &args,
                        &req.cwd,
                        req.sandbox,
                        &permissions,
                        req.mode,
                        client.as_ref(),
                        ports.project_context.as_ref(),
                        &adapters,
                        &mut confirm,
                        Some(&mut before_write),
                        None,
                        Some(&sub_cb),
                    )
                    .await
                }
            };
            let (result, usage, cancelled) = tokio::select! {
                biased;
                _ = cancel_rx => (
                    "ERROR: Subagent background dihentikan oleh pengguna.".to_string(),
                    UsageRecord::default(),
                    true,
                ),
                (res, usage) = run_fut => {
                    let s = match res {
                        Ok(s) => s,
                        Err(e) => format!("ERROR: {e}"),
                    };
                    (s, usage, false)
                }
            };
            if let Ok(mut map) = running_done.lock() {
                map.remove(&id);
            }
            if epoch_ref.load(Ordering::Acquire) == my_epoch {
                let _ = tx.send(BgMessage::BackgroundSubagentDone {
                    id,
                    epoch: my_epoch,
                    role,
                    task: task_short,
                    result,
                    usage,
                    cancelled,
                });
            }
        });
        Ok(id)
    }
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
    if let Some(ref_str) = resume {
        // ditangani di bawah
        let _ = ref_str;
    }

    let (bg_tx, mut bg_rx) = mpsc::unbounded_channel::<BgMessage>();
    let bg_spawner_impl = Arc::new(TuiBgSubagentSpawner {
        tx: bg_tx.clone(),
        client: Arc::clone(&client),
        ports: session.ports.clone(),
        permissions: Arc::new(Mutex::new(session.permissions.clone())),
        checkpoints: session.checkpoints.clone(),
        next_id: Arc::new(AtomicUsize::new(101)),
        epoch: Arc::new(AtomicU64::new(1)),
        running: Arc::new(Mutex::new(HashMap::new())),
    });
    let bg_spawner: Arc<dyn BackgroundSubagentSpawner> = bg_spawner_impl.clone();
    session.bg_subagent_spawner = Some(Arc::clone(&bg_spawner));
    let active_steer = Arc::clone(&session.steer_queue);
    let mut blocks: Vec<RenderBlock> = Vec::new();
    if let Some(ref_str) = resume {
        let res = session.resume(ref_str);
        if res.ok {
            blocks = messages_to_blocks(&session.messages);
            let queue_note = if res.queued > 0 {
                format!(" · {} antrean (`/queue run` untuk menjalankan)", res.queued)
            } else {
                String::new()
            };
            blocks.push(RenderBlock::Assistant {
                text: format!("sesi dimuat: {} ({} turn){queue_note}", res.id, res.turns),
            });
        } else {
            blocks.push(RenderBlock::Assistant {
                text: format!("{} — mulai sesi baru", res.reason),
            });
        }
    }

    // Mode TUI mengikuti mode izin sesi (sumber kebenaran: session.permission_mode,
    // diubah via /mode atau Shift+Tab; "confirm"/"auto" = nilai legacy yang dipertahankan).
    let mut mode: String = session.permission_mode.as_str().to_string();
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
    let mut confirm_queue: VecDeque<(String, oneshot::Sender<bool>)> = VecDeque::new();
    // Auto-resume intent (P03 Fase 2c): prompt tersimpan menunggu reset limit usage.
    let mut pending_resume: Option<PendingResume> = session_slot
        .as_deref()
        .and_then(|s| s.ports.config.load_pending_resume().filter(|p| p.session_id == s.id));
    if let Some(p) = &pending_resume {
        let when = chrono::DateTime::from_timestamp_millis(p.resume_at)
            .map(|dt| dt.format("%H:%M").to_string())
            .unwrap_or_else(|| "?".to_string());
        blocks.push(RenderBlock::Assistant {
            text: format!("⏳ ada prompt tersimpan untuk auto-resume pada {when} — akan dijalankan otomatis."),
        });
    }
    let mut list_picker: Option<ListPickerState> = None;
    let mut slash_index: usize = 0;
    let mut slash_dismissed = false;
    let mut at_index: usize = 0;
    let mut at_dismissed = false;
    let mut scroll_from_bottom: u16 = 0;
    let mut selection: Option<TextSelection> = None;
    let mut drag_selecting = false;
    let mut last_click: Option<(Instant, TextPos)> = None;
    let mut mouse_capture = true;
    let mut status_toast: Option<(String, Instant)> = None;
    let mut history_cache = HistoryCache::default();
    let mut rendered_vp: Option<ChatViewport> = None;
    let mut queued_prompts: Vec<String> = Vec::new();
    let mut pending_bg_notices: Vec<(String, UsageRecord)> = Vec::new();
    let mut subagent_monitor: Option<SubagentMonitorState> = None;
    let mut active_turn_block_base: Option<usize> = None;
    let mut dirty = true;

    let mut events = EventStream::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(80));
    let mut should_quit = false;
    let mut did_reset = false;

    while !should_quit {
        let elapsed_ms = busy_started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        if dirty {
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
                mode: &mode,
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
                selection,
                mouse_capture,
                status_toast: status_toast.as_ref().map(|(msg, _)| msg.as_str()),
                queued_prompts: &queued_prompts,
                subagent_monitor: subagent_monitor.as_ref(),
            };
            terminal.draw(|f| {
                rendered_vp = render_ui_cached(f, &snap, &mut history_cache);
            })?;
            dirty = false;
        }

        tokio::select! {
            _ = ticker.tick() => {
                if busy || activity.subagents.iter().any(|s| s.id >= 100 && !s.done) {
                    spinner_tick = spinner_tick.wrapping_add(1);
                    dirty = true;
                }
                if status_toast
                    .as_ref()
                    .is_some_and(|(_, ts)| ts.elapsed() >= Duration::from_secs(4))
                {
                    status_toast = None;
                    dirty = true;
                }
                // Auto-resume (P03 Fase 2c): intent jatuh tempo & sesi idle → jalankan.
                if pending_resume
                    .as_ref()
                    .is_some_and(|p| chrono::Utc::now().timestamp_millis() >= p.resume_at)
                {
                    if let Some(sess) = session_slot.take() {
                        let p = pending_resume.take().expect("baru dicek");
                        sess.ports.config.save_pending_resume(&None);
                        blocks.push(RenderBlock::Assistant {
                            text: "⏳ limit usage sudah reset — melanjutkan prompt tersimpan…".to_string(),
                        });
                        dispatch_queued_or_launch(
                            sess,
                            p.prompt,
                            stream,
                            &bg_tx,
                            &mut blocks,
                            &mut busy,
                            &mut busy_started,
                            &mut activity,
                            &mut active_cancel,
                            &mut active_task,
                            &mut active_turn_block_base,
                        );
                        dirty = true;
                    }
                    // busy → cek lagi di tick berikutnya.
                }
                // Scheduled tasks (P03 Fase 2d): tugas jatuh tempo → jalankan saat idle.
                let resume_pending = pending_resume
                    .as_ref()
                    .is_some_and(|p| chrono::Utc::now().timestamp_millis() < p.resume_at);
                if !resume_pending {
                    let now_ms = chrono::Utc::now().timestamp_millis();
                    let due = session_slot.as_deref().is_some_and(|s| {
                        s.ports
                            .config
                            .load_schedules()
                            .iter()
                            .any(|t| t.enabled && t.next_run_ms <= now_ms)
                    });
                    if due {
                        if let Some(sess) = session_slot.take() {
                            let mut tasks = sess.ports.config.load_schedules();
                            let mut prompts: Vec<String> = Vec::new();
                            for t in tasks.iter_mut() {
                                if t.enabled && t.next_run_ms <= now_ms {
                                    t.last_run_ms = Some(now_ms);
                                    t.next_run_ms = t.spec.next_run_after(now_ms);
                                    prompts.push(t.prompt.clone());
                                }
                            }
                            sess.ports.config.save_schedules(&tasks);
                            if let Some(first) = prompts.first().cloned() {
                                // Prompt ekstra masuk antrean durable berurutan.
                                if let Ok(mut q) = sess.steer_queue.lock() {
                                    for p in prompts.iter().skip(1) {
                                        q.push_back(p.clone());
                                    }
                                }
                                blocks.push(RenderBlock::Assistant {
                                    text: "⏰ tugas terjadwal jatuh tempo — mengeksekusi…".to_string(),
                                });
                                dispatch_queued_or_launch(
                                    sess,
                                    first,
                                    stream,
                                    &bg_tx,
                                    &mut blocks,
                                    &mut busy,
                                    &mut busy_started,
                                    &mut activity,
                                    &mut active_cancel,
                                    &mut active_task,
                                    &mut active_turn_block_base,
                                );
                            } else {
                                session_slot = Some(sess);
                            }
                            dirty = true;
                        }
                    }
                }
            }
            maybe_bg = bg_rx.recv() => {
                if let Some(msg) = maybe_bg {
                    dirty = true;
                    match msg {
                        BgMessage::TurnEv(ev) => match ev {
                            TurnEvent::RoundStart { round, max_rounds } => {
                                activity.phase = "Menghubungi model…".to_string();
                                activity.round = round;
                                activity.max_rounds = max_rounds;
                                activity.reasoning.clear();
                                activity.tool_output.clear();
                                activity.live_text.clear();
                                activity.subagents.retain(|s| s.id >= 100 || !s.done);
                                if let Some(ref mut mon) = subagent_monitor {
                                    if activity.subagents.is_empty() {
                                        mon.selected_idx = 0;
                                    } else {
                                        mon.selected_idx = mon.selected_idx.min(activity.subagents.len() - 1);
                                    }
                                }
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
                            TurnEvent::SubagentProgress {
                                id,
                                role,
                                task,
                                round,
                                status,
                                detail,
                                done,
                                error,
                            } => {
                                if let Some(slot) = activity.subagents.iter_mut().find(|s| s.id == id) {
                                    slot.role = role;
                                    slot.task = task;
                                    slot.round = round;
                                    slot.status = status;
                                    if let Some(d) = detail {
                                        if slot.logs.last().map(|s| s.as_str()) != Some(d.as_str()) {
                                            slot.logs.push(d);
                                            if slot.logs.len() > 150 {
                                                let drop_n = slot.logs.len() - 150;
                                                slot.logs.drain(..drop_n);
                                            }
                                        }
                                    }
                                    slot.done = done;
                                    slot.error = error;
                                } else {
                                    let mut logs = Vec::new();
                                    if let Some(d) = detail {
                                        logs.push(d);
                                    }
                                    activity.subagents.push(SubagentStatus {
                                        id,
                                        role,
                                        task,
                                        round,
                                        status,
                                        logs,
                                        done,
                                        error,
                                    });
                                    if activity.subagents.len() > 12 {
                                        if let Some(rm_idx) = activity.subagents.iter().position(|s| s.done) {
                                            activity.subagents.remove(rm_idx);
                                        }
                                    }
                                }
                            }
                            TurnEvent::SteeredUserMessage(text) => {
                                if let Some(pos) = queued_prompts.iter().position(|q| q == &text) {
                                    queued_prompts.remove(pos);
                                }
                                blocks.push(RenderBlock::User { text });
                                scroll_from_bottom = 0;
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
                            } else if pending_confirm.is_none() {
                                pending_confirm = Some((question, reply));
                            } else {
                                confirm_queue.push_back((question, reply));
                            }
                        }
                        BgMessage::BackgroundSubagentDone {
                            id,
                            epoch,
                            role,
                            task,
                            result,
                            usage,
                            cancelled,
                        } => {
                            if epoch != bg_spawner_impl.current_epoch() {
                                continue;
                            }
                            let is_err = is_tool_error_output(&result);
                            let tag = if id >= 100 {
                                format!("BG#{}", id - 100)
                            } else {
                                format!("#{id}")
                            };
                            if let Some(slot) = activity.subagents.iter_mut().find(|s| s.id == id) {
                                slot.done = true;
                                slot.error = is_err || cancelled;
                                slot.status = if cancelled {
                                    "dihentikan".to_string()
                                } else if is_err {
                                    "selesai dengan error".to_string()
                                } else {
                                    "selesai".to_string()
                                };
                            }
                            blocks.push(RenderBlock::Tool {
                                name: format!("subagent {tag} ({role})"),
                                summary: task,
                                result: result.clone(),
                                error: is_err || cancelled,
                                duration_ms: None,
                            });
                            let notice = format!("[Hasil background subagent {tag} [{role}]]:\n{result}");
                            if let Some(sess) = session_slot.as_deref_mut() {
                                if usage.total_tokens > 0 {
                                    sess.record_usage(usage);
                                }
                                sess.messages.push(ChatMessage::assistant(Some(notice), None));
                                footer_usage = sess.usage.format_footer(&sess.messages);
                                meta = collect_meta(sess);
                            } else {
                                pending_bg_notices.push((notice, usage));
                            }
                            let toast_msg = if cancelled {
                                format!("⏹ Subagent {tag} [{role}] dihentikan")
                            } else {
                                format!("✓ Subagent {tag} [{role}] selesai")
                            };
                            status_toast = Some((toast_msg, Instant::now()));
                            scroll_from_bottom = 0;
                        }
                        BgMessage::TurnDone {
                            mut session,
                            error,
                            cancelled,
                        } => {
                            active_task = None;
                            active_cancel = None;
                            busy = false;
                            busy_started = None;
                            if cancelled {
                                // Future run_turn sudah di-drop bersama semua
                                // receiver confirm miliknya — buang dialog aktif
                                // dan antrean basi agar UI tidak terus meminta
                                // jawaban untuk task yang sudah mati. Jawaban
                                // default = deny (arah aman).
                                pending_confirm = None;
                                confirm_queue.clear();
                                // Pembatalan eksplisit = user tidak menginginkan auto-resume.
                                session.ports.config.save_pending_resume(&None);
                                pending_resume = None;
                            } else {
                                // Muat ulang intent auto-resume (bila turn tadi
                                // gagal karena limit usage) + toast pemberitahuan.
                                pending_resume = session
                                    .ports
                                    .config
                                    .load_pending_resume()
                                    .filter(|p| p.session_id == session.id);
                                if let Some(p) = &pending_resume {
                                    let when = chrono::DateTime::from_timestamp_millis(p.resume_at)
                                        .map(|dt| dt.format("%H:%M").to_string())
                                        .unwrap_or_else(|| "?".to_string());
                                    status_toast = Some((
                                        format!("⏳ auto-resume dijadwalkan {when} — prompt tersimpan survive restart"),
                                        Instant::now(),
                                    ));
                                }
                            }
                            let partial_text = std::mem::take(&mut activity.live_text);
                            // Pastikan tidak ada subagent foreground (< 100) tertinggal status aktif
                            // setelah giliran induk selesai atau dibatalkan lewat Esc.
                            for s in &mut activity.subagents {
                                if s.id < 100 && !s.done {
                                    s.done = true;
                                    s.error = cancelled || error.is_some();
                                    s.status = if cancelled {
                                        "dihentikan (Esc)".to_string()
                                    } else if error.is_some() {
                                        "gagal / terhenti".to_string()
                                    } else {
                                        "selesai".to_string()
                                    };
                                    s.logs.push(format!("⏹ {}", s.status));
                                }
                            }
                            let kept_subs = std::mem::take(&mut activity.subagents);
                            activity = ActivityState {
                                subagents: kept_subs,
                                ..Default::default()
                            };
                            for (notice, u) in pending_bg_notices.drain(..) {
                                if u.total_tokens > 0 {
                                    session.record_usage(u);
                                }
                                session.messages.push(ChatMessage::assistant(Some(notice), None));
                            }
                            footer_usage = session.usage.format_footer(&session.messages);
                            current_sandbox = session.sandbox;
                            meta = collect_meta(&session);
                            exit_summary = build_exit_summary(&session);
                            workspace_files = session
                                .ports
                                .fs_tools
                                .list_workspace_files(&cwd, MAX_AT_FILES);
                            if cancelled {
                                let base_b = active_turn_block_base.take().unwrap_or(blocks.len());
                                if base_b <= blocks.len() {
                                    blocks.truncate(base_b);
                                }
                                if let Ok(mut q) = session.steer_queue.lock() {
                                    q.clear();
                                }
                                queued_prompts.clear();
                                session_slot = Some(session);
                                if !partial_text.trim().is_empty() {
                                    blocks.push(RenderBlock::Assistant {
                                        text: format!("{partial_text}\n\n⏹ Dihentikan (Esc)"),
                                    });
                                } else {
                                    blocks.push(RenderBlock::Assistant {
                                        text: "⏹ Proses dihentikan (Esc)".to_string(),
                                    });
                                }
                            } else {
                                active_turn_block_base = None;
                                if let Some(err) = error {
                                    blocks.push(RenderBlock::Assistant {
                                        text: format!("error: {err}"),
                                    });
                                }
                                if !queued_prompts.is_empty() && !should_quit && !did_reset {
                                    let next_prompt = queued_prompts.remove(0);
                                    if let Ok(mut q) = session.steer_queue.lock() {
                                        if let Some(pos) = q.iter().position(|x| x == &next_prompt) {
                                            q.remove(pos);
                                        }
                                    }
                                    mode = mode_from_session(&session);
                                    dispatch_queued_or_launch(                                        session,
                                        next_prompt,
                                        stream,
                                        &bg_tx,
                                        &mut blocks,
                                        &mut busy,
                                        &mut busy_started,
                                        &mut activity,
                                        &mut active_cancel,
                                        &mut active_task,
                                        &mut active_turn_block_base,
                                    );
                                } else {
                                    mode = mode_from_session(&session);
                                    session_slot = Some(session);
                                }
                            }
                            scroll_from_bottom = 0;
                        }
                        BgMessage::SlashDone { session, action } => {
                            active_task = None;
                            active_cancel = None;
                            busy = false;
                            busy_started = None;
                            let kept_subs = std::mem::take(&mut activity.subagents);
                            activity = ActivityState {
                                subagents: kept_subs,
                                ..Default::default()
                            };
                            current_sandbox = session.sandbox;
                            mode = mode_from_session(&session);
                            bg_spawner_impl.update_permissions(session.permissions.clone());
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
                                    let copied = copy_selection_text(&text);
                                    let msg = if copied {
                                        format!(
                                            "✓ Jawaban asisten terakhir disalin ke clipboard ({} karakter)",
                                            text.chars().count()
                                        )
                                    } else {
                                        "gagal menyalin ke clipboard".to_string()
                                    };
                                    blocks.push(RenderBlock::Assistant { text: msg });
                                    scroll_from_bottom = 0;
                                }
                                SlashAction::ToggleMouseCapture => {
                                    session_slot = Some(session);
                                    toggle_mouse_capture(&mut mouse_capture);
                                    if !mouse_capture {
                                        selection = None;
                                        drag_selecting = false;
                                    }
                                    let msg = if mouse_capture {
                                        "✓ Mode mouse TUI AKTIF: scroll roda + drag/double-klik kata untuk salin otomatis (Alt+M untuk seleksi terminal native)"
                                    } else {
                                        "✓ Mode Seleksi Terminal AKTIF [SELECT]: klik-seret & klik kanan terminal langsung aktif (PgUp/PgDn scroll · Alt+M kembali)"
                                    };
                                    blocks.push(RenderBlock::Assistant {
                                        text: msg.to_string(),
                                    });
                                    scroll_from_bottom = 0;
                                }
                                SlashAction::SubagentsPrompt => {
                                    session_slot = Some(session);
                                    let sel = activity.subagents.len().saturating_sub(1);
                                    subagent_monitor = Some(SubagentMonitorState {
                                        selected_idx: sel,
                                        scroll_from_bottom: 0,
                                    });
                                }
                                SlashAction::SubagentsStop => {
                                    session_slot = Some(session);
                                    if let Ok(stopped) = bg_spawner_impl.stop(None) {
                                        if stopped.is_empty() {
                                            blocks.push(RenderBlock::Assistant {
                                                text: "Tidak ada background subagent aktif yang berjalan.".to_string(),
                                            });
                                        } else {
                                            TuiBgSubagentSpawner::mark_stopped_in_ui(
                                                &mut activity.subagents,
                                                &stopped,
                                                "dihentikan (/subagents stop)",
                                            );
                                            status_toast = Some((
                                                format!("⏹ {} background subagent dihentikan", stopped.len()),
                                                Instant::now(),
                                            ));
                                        }
                                    }
                                    scroll_from_bottom = 0;
                                }
                                SlashAction::ResetAll => {
                                    bg_spawner_impl.bump_epoch();
                                    let _ = bg_spawner_impl.stop(None);
                                    queued_prompts.clear();
                                    if let Ok(mut q) = session.steer_queue.lock() {
                                        q.clear();
                                    }
                                    pending_bg_notices.clear();
                                    activity.subagents.clear();
                                    session_slot = Some(session);
                                    did_reset = true;
                                    should_quit = true;
                                }
                                SlashAction::SandboxChanged { output } => {
                                    session_slot = Some(session);
                                    blocks.push(RenderBlock::Assistant { text: output });
                                }
                                SlashAction::RunPrompt { text, output, .. } => {
                                    blocks.push(RenderBlock::Assistant { text: output });
                                    launch_agent_turn(
                                        session,
                                        text,
                                        stream,
                                        &bg_tx,
                                        &mut blocks,
                                        &mut busy,
                                        &mut busy_started,
                                        &mut activity,
                                        &mut active_cancel,
                                        &mut active_task,
                                        &mut active_turn_block_base,
                                    );
                                }
                                SlashAction::Cleared { .. } => {
                                    bg_spawner_impl.bump_epoch();
                                    let _ = bg_spawner_impl.stop(None);
                                    pending_bg_notices.clear();
                                    queued_prompts.clear();
                                    if let Ok(mut q) = session.steer_queue.lock() {
                                        q.clear();
                                    }
                                    blocks.clear();
                                    activity.subagents.clear();
                                    scroll_from_bottom = 0;
                                    session_slot = Some(session);
                                }
                                SlashAction::HistoryReplaced { output, .. } => {
                                    workspace_files = session
                                        .ports
                                        .fs_tools
                                        .list_workspace_files(&cwd, MAX_AT_FILES);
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
                            if !busy
                                && list_picker.is_none()
                                && pending_confirm.is_none()
                                && !queued_prompts.is_empty()
                                && !should_quit
                                && !did_reset
                            {
                                if let Some(sess) = session_slot.take() {
                                    let next_prompt = queued_prompts.remove(0);
                                    if let Ok(mut q) = sess.steer_queue.lock() {
                                        if let Some(pos) = q.iter().position(|x| x == &next_prompt) {
                                            q.remove(pos);
                                        }
                                    }
                                    dispatch_queued_or_launch(
                                        sess,
                                        next_prompt,
                                        stream,
                                        &bg_tx,
                                        &mut blocks,
                                        &mut busy,
                                        &mut busy_started,
                                        &mut activity,
                                        &mut active_cancel,
                                        &mut active_task,
                                        &mut active_turn_block_base,
                                    );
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
                            let kept_subs = std::mem::take(&mut activity.subagents);
                            activity = ActivityState {
                                subagents: kept_subs,
                                ..Default::default()
                            };
                            blocks.push(RenderBlock::Assistant {
                                text: "⏹ Memuat daftar model dibatalkan (Esc)".to_string(),
                            });
                            scroll_from_bottom = 0;
                            if !queued_prompts.is_empty() && !should_quit && !did_reset {
                                if let Some(sess) = session_slot.take() {
                                    let next_prompt = queued_prompts.remove(0);
                                    if let Ok(mut q) = sess.steer_queue.lock() {
                                        if let Some(pos) = q.iter().position(|x| x == &next_prompt) {
                                            q.remove(pos);
                                        }
                                    }
                                    dispatch_queued_or_launch(
                                        sess,
                                        next_prompt,
                                        stream,
                                        &bg_tx,
                                        &mut blocks,
                                        &mut busy,
                                        &mut busy_started,
                                        &mut activity,
                                        &mut active_cancel,
                                        &mut active_task,
                                        &mut active_turn_block_base,
                                    );
                                }
                            }
                        }
                        BgMessage::ModelsFetched { arg, result } => {
                            active_task = None;
                            active_cancel = None;
                            busy = false;
                            busy_started = None;
                            let kept_subs = std::mem::take(&mut activity.subagents);
                            activity = ActivityState {
                                subagents: kept_subs,
                                ..Default::default()
                            };
                            let active_model = client.model();
                            match result {
                                Ok(models) => {
                                    if !arg.is_empty() && models.iter().any(|m| m == &arg) {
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
                                    blocks.push(RenderBlock::Assistant {
                                        text: format!(
                                            "{err}\nmodel aktif: {}\nketik manual: /model <model-id>",
                                            client.model()
                                        ),
                                    });
                                }
                            }
                            if !busy
                                && list_picker.is_none()
                                && pending_confirm.is_none()
                                && !queued_prompts.is_empty()
                                && !should_quit
                                && !did_reset
                            {
                                if let Some(sess) = session_slot.take() {
                                    let next_prompt = queued_prompts.remove(0);
                                    if let Ok(mut q) = sess.steer_queue.lock() {
                                        if let Some(pos) = q.iter().position(|x| x == &next_prompt) {
                                            q.remove(pos);
                                        }
                                    }
                                    dispatch_queued_or_launch(
                                        sess,
                                        next_prompt,
                                        stream,
                                        &bg_tx,
                                        &mut blocks,
                                        &mut busy,
                                        &mut busy_started,
                                        &mut activity,
                                        &mut active_cancel,
                                        &mut active_task,
                                        &mut active_turn_block_base,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            maybe_ev = events.next() => {
                let Some(Ok(first_ev)) = maybe_ev else { break; };
                let batch = drain_queued_events(first_ev, &mut events);
                let mut ev_idx = 0usize;
                while ev_idx < batch.len() {
                    if should_quit {
                        break;
                    }
                    let cur_idx = ev_idx;
                    ev_idx += 1;
                    let ev = batch[cur_idx].clone();
                    if event_may_change_ui(&ev, drag_selecting) {
                        dirty = true;
                    }
                    let burst_following = has_following_key_input(&batch, cur_idx);
                    match ev {
                        Event::Resize(_, _) => {
                            dirty = true;
                        }
                        Event::Paste(raw) => {
                            selection = None;
                            if let Some(picker) = list_picker.as_mut() {
                                let clean: String = raw
                                    .chars()
                                    .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
                                    .collect();
                                picker.filter.push_str(clean.trim());
                                picker.index = 0;
                            } else if pending_confirm.is_none() && subagent_monitor.is_none() {
                                let normalized = normalize_pasted_text(&raw);
                                insert_str_at(&mut input, &mut cursor, &normalized);
                                history_pos = None;
                                slash_index = 0;
                                slash_dismissed = true;
                                at_index = 0;
                                at_dismissed = true;
                            }
                        }
                        Event::Mouse(me) => match me.kind {
                            MouseEventKind::ScrollUp => {
                                if let Some(picker) = list_picker.as_mut() {
                                    picker.index = picker.index.saturating_sub(1);
                                } else if let Some(ref mut mon) = subagent_monitor {
                                    mon.scroll_from_bottom = mon.scroll_from_bottom.saturating_add(3);
                                } else {
                                    clamp_scroll_up(&mut scroll_from_bottom, 3, rendered_vp);
                                }
                            }
                            MouseEventKind::ScrollDown => {
                                if let Some(picker) = list_picker.as_mut() {
                                    let len = picker.filtered().len();
                                    if len > 0 {
                                        picker.index = (picker.index + 1).min(len - 1);
                                    }
                                } else if let Some(ref mut mon) = subagent_monitor {
                                    mon.scroll_from_bottom = mon.scroll_from_bottom.saturating_sub(3);
                                } else {
                                    scroll_from_bottom = scroll_from_bottom.saturating_sub(3);
                                }
                            }
                            MouseEventKind::Down(MouseButton::Left)
                                if list_picker.is_none()
                                    && pending_confirm.is_none()
                                    && subagent_monitor.is_none() =>
                            {
                                if let Some(vp) = rendered_vp {
                                    let rows = &history_cache.rows;
                                    if let Some(pos) = screen_to_text_pos(vp, rows, me.column, me.row, false) {
                                        let is_double = last_click.as_ref().is_some_and(|(ts, prev)| {
                                            ts.elapsed() <= Duration::from_millis(400)
                                                && prev.row == pos.row
                                                && prev.col.abs_diff(pos.col) <= 1
                                        });
                                        if is_double {
                                            let word_sel = expand_word_at(rows, pos);
                                            selection = Some(word_sel);
                                            drag_selecting = false;
                                            last_click = None;
                                            let word = extract_selected_text(rows, word_sel);
                                            if !word.is_empty() && copy_selection_text(&word) {
                                                status_toast = Some((
                                                    format!("✓ Kata disalin ({} kar)", word.chars().count()),
                                                    Instant::now(),
                                                ));
                                            }
                                        } else {
                                            selection = Some(TextSelection {
                                                anchor: pos,
                                                focus: pos,
                                            });
                                            drag_selecting = true;
                                            last_click = Some((Instant::now(), pos));
                                        }
                                    } else {
                                        selection = None;
                                        drag_selecting = false;
                                    }
                                }
                            }
                            MouseEventKind::Drag(MouseButton::Left)
                                if drag_selecting && subagent_monitor.is_none() =>
                            {
                                if let Some(vp) = rendered_vp {
                                    let rows = &history_cache.rows;
                                    if me.row <= vp.rect.y {
                                        clamp_scroll_up(&mut scroll_from_bottom, 1, rendered_vp);
                                    } else if me.row + 1 >= vp.rect.y + vp.rect.height {
                                        scroll_from_bottom = scroll_from_bottom.saturating_sub(1);
                                    }
                                    if let Some(pos) = screen_to_text_pos(vp, rows, me.column, me.row, true) {
                                        if let Some(ref mut sel) = selection {
                                            sel.focus = pos;
                                        }
                                    }
                                }
                            }
                            MouseEventKind::Up(MouseButton::Left) if drag_selecting => {
                                drag_selecting = false;
                                if let (Some(sel), Some(_)) = (selection, rendered_vp) {
                                    let rows = &history_cache.rows;
                                    if sel.is_empty() {
                                        selection = None;
                                    } else {
                                        let chosen = extract_selected_text(rows, sel);
                                        if !chosen.trim().is_empty() && copy_selection_text(&chosen) {
                                            status_toast = Some((
                                                format!("✓ Disalin ({} kar)", chosen.chars().count()),
                                                Instant::now(),
                                            ));
                                        }
                                    }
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
                            // Buka/tutup monitor log subagent live via Ctrl+O
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                && matches!(key.code, KeyCode::Char('o') | KeyCode::Char('O'))
                            {
                                if subagent_monitor.is_some() {
                                    subagent_monitor = None;
                                } else if pending_confirm.is_none() && list_picker.is_none() {
                                    let sel = activity.subagents.len().saturating_sub(1);
                                    subagent_monitor = Some(SubagentMonitorState {
                                        selected_idx: sel,
                                        scroll_from_bottom: 0,
                                    });
                                }
                                continue;
                            }
                            // Hapus antrean prompt via Alt+X
                            if key.modifiers.contains(KeyModifiers::ALT)
                                && matches!(key.code, KeyCode::Char('x') | KeyCode::Char('X'))
                            {
                                if !queued_prompts.is_empty() {
                                    queued_prompts.clear();
                                    if let Ok(mut q) = active_steer.lock() {
                                        q.clear();
                                    }
                                    status_toast = Some(("Antrean prompt dibersihkan".to_string(), Instant::now()));
                                }
                                continue;
                            }
                            // Toggle seleksi terminal native <-> mouse scroll/drag (Alt+M)
                            if key.modifiers.contains(KeyModifiers::ALT)
                                && matches!(key.code, KeyCode::Char('m') | KeyCode::Char('M'))
                            {
                                toggle_mouse_capture(&mut mouse_capture);
                                if !mouse_capture {
                                    selection = None;
                                    drag_selecting = false;
                                }
                                status_toast = Some((
                                    if mouse_capture {
                                        "Mouse TUI aktif (drag/double-klik salin)".to_string()
                                    } else {
                                        "Mode seleksi terminal [SELECT] aktif".to_string()
                                    },
                                    Instant::now(),
                                ));
                                continue;
                            }
                            // Paste clipboard fallback via Ctrl+V / Alt+V
                            if (key.modifiers.contains(KeyModifiers::CONTROL)
                                || key.modifiers.contains(KeyModifiers::ALT))
                                && matches!(key.code, KeyCode::Char('v') | KeyCode::Char('V'))
                            {
                                match paste_from_clipboard() {
                                    Ok(raw) if !raw.is_empty() => {
                                        selection = None;
                                        if let Some(picker) = list_picker.as_mut() {
                                            let clean: String = raw
                                                .chars()
                                                .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
                                                .collect();
                                            picker.filter.push_str(clean.trim());
                                            picker.index = 0;
                                        } else if pending_confirm.is_none()
                                            && subagent_monitor.is_none()
                                        {
                                            let normalized = normalize_pasted_text(&raw);
                                            let nchars = normalized.chars().count();
                                            insert_str_at(&mut input, &mut cursor, &normalized);
                                            history_pos = None;
                                            slash_index = 0;
                                            slash_dismissed = true;
                                            at_index = 0;
                                            at_dismissed = true;
                                            status_toast = Some((
                                                format!("✓ Ditempel ({nchars} kar)"),
                                                Instant::now(),
                                            ));
                                        }
                                    }
                                    Ok(_) => {}
                                    Err(e) => {
                                        status_toast = Some((e, Instant::now()));
                                    }
                                }
                                continue;
                            }

                        // 1. Dialog konfirmasi y/n aktif
                        if pending_confirm.is_some() {
                            match key.code {
                                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                                    if let Some((_, tx)) = pending_confirm.take() {
                                        let _ = tx.send(true);
                                    }
                                    pending_confirm = confirm_queue.pop_front();
                                }
                                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                                    if let Some((_, tx)) = pending_confirm.take() {
                                        let _ = tx.send(false);
                                    }
                                    pending_confirm = confirm_queue.pop_front();
                                }
                                _ => {}
                            }
                            continue;
                        }

                            // 1b. Overlay Monitor Subagent Live (Ctrl+O / /subagents)
                            if let Some(mut mon) = subagent_monitor.take() {
                                let total = activity.subagents.len();
                                match key.code {
                                    KeyCode::Esc => {}
                                    KeyCode::Tab | KeyCode::Right => {
                                        if total > 0 {
                                            mon.selected_idx = (mon.selected_idx + 1) % total;
                                            mon.scroll_from_bottom = 0;
                                        }
                                        subagent_monitor = Some(mon);
                                    }
                                    KeyCode::BackTab | KeyCode::Left => {
                                        if total > 0 {
                                            mon.selected_idx = if mon.selected_idx == 0 {
                                                total - 1
                                            } else {
                                                mon.selected_idx - 1
                                            };
                                            mon.scroll_from_bottom = 0;
                                        }
                                        subagent_monitor = Some(mon);
                                    }
                                    KeyCode::Up => {
                                        mon.scroll_from_bottom = mon.scroll_from_bottom.saturating_add(1);
                                        subagent_monitor = Some(mon);
                                    }
                                    KeyCode::Down => {
                                        mon.scroll_from_bottom = mon.scroll_from_bottom.saturating_sub(1);
                                        subagent_monitor = Some(mon);
                                    }
                                    KeyCode::PageUp => {
                                        mon.scroll_from_bottom = mon.scroll_from_bottom.saturating_add(8);
                                        subagent_monitor = Some(mon);
                                    }
                                    KeyCode::PageDown => {
                                        mon.scroll_from_bottom = mon.scroll_from_bottom.saturating_sub(8);
                                        subagent_monitor = Some(mon);
                                    }
                                    KeyCode::End => {
                                        mon.scroll_from_bottom = 0;
                                        subagent_monitor = Some(mon);
                                    }
                                    KeyCode::Char('x') | KeyCode::Char('X') | KeyCode::Delete => {
                                        if let Some(sub) = activity.subagents.get(mon.selected_idx) {
                                            if !sub.done && sub.id >= 100 {
                                                let sub_id = sub.id;
                                                if let Ok(stopped) = bg_spawner_impl.stop(Some(sub_id)) {
                                                    TuiBgSubagentSpawner::mark_stopped_in_ui(
                                                        &mut activity.subagents,
                                                        &stopped,
                                                        "dihentikan (Ctrl+O)",
                                                    );
                                                    status_toast = Some((
                                                        format!("⏹ BG#{} dihentikan", sub_id - 100),
                                                        Instant::now(),
                                                    ));
                                                }
                                            } else if !sub.done && busy {
                                                status_toast = Some((
                                                    "Subagent utama berjalan — tekan Esc di luar modal untuk hentikan".to_string(),
                                                    Instant::now(),
                                                ));
                                            }
                                        }
                                        subagent_monitor = Some(mon);
                                    }
                                    _ => {
                                        subagent_monitor = Some(mon);
                                    }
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
                                            let kept_subs = std::mem::take(&mut activity.subagents);
                                            activity = ActivityState {
                                                phase: format!("Mencari \"{q}\" di skills.sh…"),
                                                subagents: kept_subs,
                                                ..Default::default()
                                            };
                                            let tx = bg_tx.clone();
                                            active_task = Some(tokio::spawn(async move {
                                                // Pencarian skills.sh read-only tetap
                                                // dijalankan sampai selesai (aman).
                                                let action =
                                                    dispatch_slash_command(&mut sess, &cmd, Surface::Tui)
                                                        .await;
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
                                            let kept_subs = std::mem::take(&mut activity.subagents);
                                            activity = ActivityState {
                                                phase: format!("Menginstall skill {chosen_id} dari skills.sh…"),
                                                subagents: kept_subs,
                                                ..Default::default()
                                            };
                                            let tx = bg_tx.clone();
                                            active_task = Some(tokio::spawn(async move {
                                                // Instalasi skill MUTASI state — tidak boleh
                                                // di-drop di tengah jalan (skill setengah
                                                // terpasang). Selalu jalankan sampai selesai.
                                                let action =
                                                    dispatch_slash_command(&mut sess, &cmd, Surface::Tui)
                                                        .await;
                                                let _ = tx.send(BgMessage::SlashDone {
                                                    session: sess,
                                                    action,
                                                });
                                            }));
                                        }
                                    } else {
                                        let prev_cwd_str = cwd_str.clone();
                                        let history_changed = apply_picker_selection(
                                            picker.kind,
                                            &chosen_id,
                                            client.as_ref(),
                                            session_slot.as_deref_mut(),
                                            &mut blocks,
                                            &mut meta,
                                            &mut exit_summary,
                                            &mut footer_usage,
                                        );
                                        if history_changed {
                                            if picker.kind == PickerKind::Resume {
                                                if let Some(sess) = session_slot.as_deref() {
                                                    let next_cwd = sess.cwd.to_string_lossy().into_owned();
                                                    if next_cwd != prev_cwd_str {
                                                        cwd_str = next_cwd;
                                                        cwd = sess.cwd.clone();
                                                        workspace_files = sess
                                                            .ports
                                                            .fs_tools
                                                            .list_workspace_files(&cwd, MAX_AT_FILES);
                                                    }
                                                    current_sandbox = sess.sandbox;
                                                    bg_spawner_impl.bump_epoch();
                                                    let _ = bg_spawner_impl.stop(None);
                                                    bg_spawner_impl.update_permissions(sess.permissions.clone());
                                                    activity.subagents.clear();
                                                    pending_bg_notices.clear();
                                                    queued_prompts.clear();
                                                    if let Ok(mut q) = sess.steer_queue.lock() {
                                                        q.clear();
                                                    }
                                                }
                                            } else if picker.kind == PickerKind::Undo {
                                                if let Some(sess) = session_slot.as_deref() {
                                                    workspace_files = sess
                                                        .ports
                                                        .fs_tools
                                                        .list_workspace_files(&cwd, MAX_AT_FILES);
                                                }
                                            }
                                        }
                                    }
                                    scroll_from_bottom = 0;
                                }
                            }
                            continue;
                        }

                            // 3a. Navigasi Slash Command Popup (`/`)
                            let popup_active = !busy
                                && !burst_following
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
                            let at_active = if !busy && !burst_following && !popup_active && !at_dismissed {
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
                                    selection = None;
                                    drag_selecting = false;
                                    if busy {
                                        if let Some(cancel_tx) = active_cancel.take() {
                                            let _ = cancel_tx.send(());
                                            activity.phase = "Menghentikan proses…".to_string();
                                        } else {
                                            // Slash command berjalan tanpa jalur cancel:
                                            // state sesi tidak aman dipotong di tengah mutasi.
                                            status_toast = Some((
                                                "Slash command sedang berjalan dan harus diselesaikan (tidak aman dibatalkan di tengah mutasi).".to_string(),
                                                Instant::now(),
                                            ));
                                        }
                                    } else if activity.subagents.iter().any(|s| s.id >= 100 && !s.done) {
                                        if let Ok(stopped) = bg_spawner_impl.stop(None) {
                                            if !stopped.is_empty() {
                                                TuiBgSubagentSpawner::mark_stopped_in_ui(
                                                    &mut activity.subagents,
                                                    &stopped,
                                                    "dihentikan (Esc)",
                                                );
                                                status_toast = Some((
                                                    format!("⏹ {} background subagent dihentikan", stopped.len()),
                                                    Instant::now(),
                                                ));
                                            }
                                        }
                                    } else {
                                        slash_dismissed = true;
                                        at_dismissed = true;
                                    }
                                }
                                KeyCode::Tab if burst_following => {
                                    insert_str_at(&mut input, &mut cursor, "    ");
                                    history_pos = None;
                                    slash_dismissed = true;
                                    at_dismissed = true;
                                }
                                KeyCode::BackTab | KeyCode::Tab => {
                                    // Siklus 3 mode izin; saat idle langsung dipersist ke sesi.
                                    if let Some(mut sess) = session_slot.take() {
                                        let next = match sess.permission_mode {
                                            PermissionMode::Supervised => PermissionMode::AutoAcceptEdits,
                                            PermissionMode::AutoAcceptEdits => PermissionMode::FullAccess,
                                            PermissionMode::FullAccess => PermissionMode::Supervised,
                                        };
                                        sess.set_mode(next);
                                        mode = next.as_str().to_string();
                                        session_slot = Some(sess);
                                    } else {
                                        mode = match PermissionMode::parse(&mode) {
                                            Some(PermissionMode::Supervised) => {
                                                PermissionMode::AutoAcceptEdits.as_str().to_string()
                                            }
                                            Some(PermissionMode::AutoAcceptEdits) => {
                                                PermissionMode::FullAccess.as_str().to_string()
                                            }
                                            _ => PermissionMode::Supervised.as_str().to_string(),
                                        };
                                    }
                                }
                            KeyCode::PageUp => {
                                clamp_scroll_up(&mut scroll_from_bottom, 6, rendered_vp);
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
                                if burst_following
                                    || key.modifiers.contains(KeyModifiers::SHIFT)
                                    || key.modifiers.contains(KeyModifiers::ALT) =>
                            {
                                insert_char_at(&mut input, &mut cursor, '\n');
                                history_pos = None;
                                slash_dismissed = true;
                                at_dismissed = burst_following;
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
                                if matches!(text.as_str(), "/subagents" | "/subagent") {
                                    input.clear();
                                    cursor = 0;
                                    slash_dismissed = false;
                                    let sel = activity.subagents.len().saturating_sub(1);
                                    subagent_monitor = Some(SubagentMonitorState {
                                        selected_idx: sel,
                                        scroll_from_bottom: 0,
                                    });
                                    continue;
                                }
                                if matches!(text.as_str(), "/subagents stop" | "/subagent stop") {
                                    input.clear();
                                    cursor = 0;
                                    slash_dismissed = false;
                                    if let Ok(stopped) = bg_spawner_impl.stop(None) {
                                        if stopped.is_empty() {
                                            status_toast = Some((
                                                "Tidak ada background subagent aktif".to_string(),
                                                Instant::now(),
                                            ));
                                        } else {
                                            TuiBgSubagentSpawner::mark_stopped_in_ui(
                                                &mut activity.subagents,
                                                &stopped,
                                                "dihentikan (/subagents stop)",
                                            );
                                            status_toast = Some((
                                                format!("⏹ {} background subagent dihentikan", stopped.len()),
                                                Instant::now(),
                                            ));
                                        }
                                    }
                                    continue;
                                }
                                if busy {
                                    // Jangan blokir prompt user saat agent/subagent sedang bekerja:
                                    // antrekan & sisipkan otomatis ke giliran berjalan / berikutnya!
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
                                    selection = None;

                                    if text == "/mouse" {
                                        toggle_mouse_capture(&mut mouse_capture);
                                        if !mouse_capture {
                                            selection = None;
                                            drag_selecting = false;
                                        }
                                        status_toast = Some((
                                            if mouse_capture {
                                                "Mouse TUI aktif".to_string()
                                            } else {
                                                "Mode [SELECT] aktif".to_string()
                                            },
                                            Instant::now(),
                                        ));
                                        continue;
                                    }

                                    let is_slash = text.starts_with('/')
                                        && !text.contains('\n')
                                        && is_known_slash_command(
                                            text.split_whitespace().next().unwrap_or(""),
                                        );
                                    queued_prompts.push(text.clone());
                                    if !is_slash {
                                        if let Ok(mut q) = active_steer.lock() {
                                            q.push_back(text.clone());
                                        }
                                    }
                                    let toast = if is_slash {
                                        let cmd = text.split_whitespace().next().unwrap_or(&text);
                                        format!("✓ Perintah {cmd} masuk antrean (#{})", queued_prompts.len())
                                    } else {
                                        format!("✓ Prompt masuk antrean (#{})", queued_prompts.len())
                                    };
                                    status_toast = Some((toast, Instant::now()));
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
                                selection = None;

                                let Some(mut sess) = session_slot.take() else { continue; };

                                if text.starts_with('/') && !text.contains('\n') {
                                    let cmd_token = text.split_whitespace().next().unwrap_or("");
                                    if is_known_slash_command(cmd_token) {
                                        busy = true;
                                        busy_started = Some(Instant::now());
                                        let kept_subs = std::mem::take(&mut activity.subagents);
                                        activity = ActivityState {
                                            phase: format!("Menjalankan {cmd_token}…"),
                                            subagents: kept_subs,
                                            ..Default::default()
                                        };
                                        let tx = bg_tx.clone();
                                        active_task = Some(tokio::spawn(async move {
                                            // Slash command tidak boleh di-drop oleh Esc:
                                            // membatalkan di tengah bisa meninggalkan state
                                            // sesi setengah-mutasi tanpa rollback. Biarkan
                                            // berjalan sampai selesai agar state konsisten.
                                            let action =
                                                dispatch_slash_command(&mut sess, &text, Surface::Tui)
                                                    .await;
                                            let _ = tx.send(BgMessage::SlashDone {
                                                session: sess,
                                                action,
                                            });
                                        }));
                                        continue;
                                    }
                                }

                                launch_agent_turn(
                                    sess,
                                    text,
                                    stream,
                                    &bg_tx,
                                    &mut blocks,
                                    &mut busy,
                                    &mut busy_started,
                                    &mut activity,
                                    &mut active_cancel,
                                    &mut active_task,
                                    &mut active_turn_block_base,
                                );
                            }
                            KeyCode::Char(ch)
                                if !key.modifiers.contains(KeyModifiers::CONTROL)
                                    && !key.modifiers.contains(KeyModifiers::ALT) =>
                            {
                                selection = None;
                                let mut run = String::from(ch);
                                while ev_idx < batch.len() {
                                    if let Event::Key(next_k) = batch[ev_idx] {
                                        if next_k.kind == KeyEventKind::Press
                                            && !next_k.modifiers.contains(KeyModifiers::CONTROL)
                                            && !next_k.modifiers.contains(KeyModifiers::ALT)
                                        {
                                            if let KeyCode::Char(c2) = next_k.code {
                                                run.push(c2);
                                                ev_idx += 1;
                                                continue;
                                            }
                                        }
                                    }
                                    break;
                                }
                                let post_burst = matches!(batch.get(ev_idx), Some(Event::Paste(_)))
                                    || has_following_key_input(&batch, ev_idx);
                                let long_paste_burst = run.len() > 24 || post_burst;
                                insert_str_at(&mut input, &mut cursor, &run);
                                history_pos = None;
                                slash_index = 0;
                                slash_dismissed = long_paste_burst;
                                at_index = 0;
                                at_dismissed = long_paste_burst;
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                    }
                }
            }
        }
    }

    let _ = bg_spawner_impl.stop(None);
    if let Some((_, tx)) = pending_confirm.take() {
        let _ = tx.send(false);
    }
    while let Some((_, tx)) = confirm_queue.pop_front() {
        let _ = tx.send(false);
    }
    if let Some(cancel_tx) = active_cancel.take() {
        let _ = cancel_tx.send(());
    }
    if let Some(handle) = active_task.take() {
        let wait_until = tokio::time::Instant::now() + Duration::from_millis(1200);
        while session_slot.is_none() && tokio::time::Instant::now() < wait_until {
            tokio::select! {
                maybe_msg = bg_rx.recv() => match maybe_msg {
                    Some(BgMessage::TurnDone { session, .. })
                    | Some(BgMessage::SlashDone { session, .. }) => {
                        session_slot = Some(session);
                        break;
                    }
                    Some(BgMessage::ConfirmRequest { reply, .. }) => {
                        let _ = reply.send(false);
                    }
                    Some(_) => {}
                    None => break,
                },
                _ = tokio::time::sleep_until(wait_until) => break,
            }
        }
        if session_slot.is_none() {
            handle.abort();
        } else {
            let _ = handle.await;
        }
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
                && !key.modifiers.contains(KeyModifiers::ALT)
                && !ch.is_control() =>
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
) -> bool {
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
            false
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
                    return true;
                }
                blocks.push(RenderBlock::Assistant { text: res.reason });
            }
            false
        }
        PickerKind::Undo => {
            if let Some(sess) = session_opt {
                let res = sess.undo(Some(chosen_id));
                if res.ok {
                    let out = sess
                        .checkpoints
                        .as_ref()
                        .and_then(|c| c.lock().ok())
                        .map(|c| c.format_undo_result(&res, &sess.cwd))
                        .unwrap_or_else(|| "undo berhasil".to_string());
                    *blocks = messages_to_blocks(&sess.messages);
                    blocks.push(RenderBlock::Assistant { text: out });
                    *meta = collect_meta(sess);
                    *exit_summary = build_exit_summary(sess);
                    *footer_usage = sess.usage.format_footer(&sess.messages);
                    return true;
                }
                blocks.push(RenderBlock::Assistant { text: res.reason });
            }
            false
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
            false
        }
        PickerKind::SkillInstall => false,
    }
}

/// Ekstrak token `@query` tepat sebelum `cursor` secara O(panjang kata) tanpa mengalokasi `Vec<char>`.
fn extract_at_query(input: &str, cursor: usize) -> Option<(usize, usize, String)> {
    let total_chars = if input.is_ascii() {
        input.len()
    } else {
        input.chars().count()
    };
    let cur = cursor.min(total_chars);
    let cur_byte = char_to_byte_idx(input, cur);
    let prefix = &input[..cur_byte];

    let mut word_start_byte = 0usize;
    let mut chars_in_word = 0usize;
    for (b_idx, ch) in prefix.char_indices().rev() {
        if ch.is_whitespace() {
            word_start_byte = b_idx + ch.len_utf8();
            break;
        }
        chars_in_word += 1;
    }
    let word = &prefix[word_start_byte..];
    if let Some(q) = word.strip_prefix('@') {
        let start_char = cur.saturating_sub(chars_in_word);
        return Some((start_char, cur, q.to_string()));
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
    if s.is_ascii() {
        return char_idx.min(s.len());
    }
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
    *cursor += if text.is_ascii() {
        text.len()
    } else {
        text.chars().count()
    };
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

fn toggle_mouse_capture(mouse_capture: &mut bool) {
    *mouse_capture = !*mouse_capture;
    if *mouse_capture {
        let _ = execute!(io::stdout(), EnableMouseCapture);
    } else {
        let _ = execute!(io::stdout(), DisableMouseCapture);
    }
}

fn copy_selection_text(text: &str) -> bool {
    if copy_to_clipboard(text).is_ok() {
        return true;
    }
    let osc = encode_osc52_copy(text);
    let mut out = io::stdout();
    out.write_all(osc.as_bytes()).is_ok() && out.flush().is_ok()
}

fn screen_to_text_pos(
    vp: ChatViewport,
    rows: &[HistoryRow],
    col: u16,
    row: u16,
    clamp_to_rect: bool,
) -> Option<TextPos> {
    if rows.is_empty() || vp.rect.width == 0 || vp.rect.height == 0 {
        return None;
    }
    let inside_x = col >= vp.rect.x && col < vp.rect.x + vp.rect.width;
    let inside_y = row >= vp.rect.y && row < vp.rect.y + vp.rect.height;
    if !clamp_to_rect && (!inside_x || !inside_y) {
        return None;
    }
    let cx = col.clamp(vp.rect.x, vp.rect.x + vp.rect.width - 1);
    let cy = row.clamp(vp.rect.y, vp.rect.y + vp.rect.height - 1);
    let rel_y = (cy - vp.rect.y) as usize;
    let doc_row = (vp.scroll_y + rel_y).min(rows.len() - 1);
    let rel_x = (cx - vp.rect.x) as usize;
    let max_col = rows[doc_row].cells.len().saturating_sub(1);
    Some(TextPos {
        row: doc_row,
        col: rel_x.min(max_col),
    })
}

fn drain_queued_events(first: Event, events: &mut EventStream) -> Vec<Event> {
    let mut batch = Vec::with_capacity(8);
    push_coalesced_event(&mut batch, first);
    for _ in 0..16_384 {
        match events.next().now_or_never() {
            Some(Some(Ok(ev))) => push_coalesced_event(&mut batch, ev),
            _ => break,
        }
    }
    batch
}

fn event_may_change_ui(ev: &Event, drag_selecting: bool) -> bool {
    match ev {
        Event::Mouse(me) => {
            matches!(
                me.kind,
                MouseEventKind::ScrollUp
                    | MouseEventKind::ScrollDown
                    | MouseEventKind::Down(MouseButton::Left)
                    | MouseEventKind::Up(MouseButton::Left)
            ) || (drag_selecting && matches!(me.kind, MouseEventKind::Drag(MouseButton::Left)))
        }
        Event::Key(k) => k.kind == KeyEventKind::Press,
        Event::Paste(_) | Event::Resize(_, _) => true,
        _ => false,
    }
}

fn push_coalesced_event(batch: &mut Vec<Event>, ev: Event) {
    if let (Some(Event::Paste(prev)), Event::Paste(ref next)) = (batch.last_mut(), &ev) {
        prev.push_str(next);
        return;
    }
    batch.push(ev);
}

fn has_following_key_input(batch: &[Event], idx: usize) -> bool {
    batch.get(idx + 1..).unwrap_or(&[]).iter().any(|ev| match ev {
        Event::Paste(_) => true,
        Event::Key(k) if k.kind == KeyEventKind::Press => matches!(
            k.code,
            KeyCode::Char(_) | KeyCode::Enter | KeyCode::Tab
        ),
        _ => false,
    })
}

fn clamp_scroll_up(scroll_from_bottom: &mut u16, delta: u16, vp: Option<ChatViewport>) {
    let max_sc = vp
        .map(|v| {
            v.total_rows
                .saturating_sub(v.rect.height as usize)
                .min(u16::MAX as usize) as u16
        })
        .unwrap_or(u16::MAX);
    *scroll_from_bottom = scroll_from_bottom.saturating_add(delta).min(max_sc);
}

#[allow(clippy::too_many_arguments)]
fn dispatch_queued_or_launch(
    mut sess: Box<AgentSession>,
    text: String,
    stream: bool,
    bg_tx: &mpsc::UnboundedSender<BgMessage>,
    blocks: &mut Vec<RenderBlock>,
    busy: &mut bool,
    busy_started: &mut Option<Instant>,
    activity: &mut ActivityState,
    active_cancel: &mut Option<oneshot::Sender<()>>,
    active_task: &mut Option<tokio::task::JoinHandle<()>>,
    active_turn_block_base: &mut Option<usize>,
) {
    if text.starts_with('/') && !text.contains('\n') {
        let cmd_token = text.split_whitespace().next().unwrap_or("");
        if is_known_slash_command(cmd_token) {
            *busy = true;
            *busy_started = Some(Instant::now());
            let kept_subs = std::mem::take(&mut activity.subagents);
            *activity = ActivityState {
                phase: format!("Menjalankan {cmd_token}…"),
                subagents: kept_subs,
                ..Default::default()
            };
            let tx = bg_tx.clone();
            *active_task = Some(tokio::spawn(async move {
                // Slash command tidak boleh di-drop oleh Esc (state setengah-mutasi).
                let action = dispatch_slash_command(&mut sess, &text, Surface::Tui).await;
                let _ = tx.send(BgMessage::SlashDone {
                    session: sess,
                    action,
                });
            }));
            return;
        }
    }
    launch_agent_turn(
        sess,
        text,
        stream,
        bg_tx,
        blocks,
        busy,
        busy_started,
        activity,
        active_cancel,
        active_task,
        active_turn_block_base,
    );
}

#[allow(clippy::too_many_arguments)]
fn launch_agent_turn(
    mut sess: Box<AgentSession>,
    text: String,
    stream: bool,
    bg_tx: &mpsc::UnboundedSender<BgMessage>,
    blocks: &mut Vec<RenderBlock>,
    busy: &mut bool,
    busy_started: &mut Option<Instant>,
    activity: &mut ActivityState,
    active_cancel: &mut Option<oneshot::Sender<()>>,
    active_task: &mut Option<tokio::task::JoinHandle<()>>,
    active_turn_block_base: &mut Option<usize>,
) {
    *active_turn_block_base = Some(blocks.len());
    let base_msg_len = sess.messages.len();
    blocks.push(RenderBlock::User { text: text.clone() });
    *busy = true;
    *busy_started = Some(Instant::now());
    let kept_subs = std::mem::take(&mut activity.subagents);
    *activity = ActivityState {
        phase: "Menyiapkan konteks…".to_string(),
        subagents: kept_subs,
        ..Default::default()
    };

    let tx = bg_tx.clone();
    let tx_confirm = tx.clone();
    let tx_ev = tx.clone();
    let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
    *active_cancel = Some(cancel_tx);
    *active_task = Some(tokio::spawn(async move {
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
        let mut on_ev = |ev: TurnEvent| {
            let _ = tx_ev.send(BgMessage::TurnEv(ev));
        };
        let (error, cancelled) = tokio::select! {
            biased;
            _ = cancel_rx => {
                rollback_turn_to(&mut sess.messages, base_msg_len);
                if let Some(cp) = sess.checkpoints.as_ref() {
                    if let Ok(mut cp) = cp.lock() {
                        cp.commit_turn();
                    }
                }
                (None, true)
            }
            res = run_turn(&mut sess, &text, stream, true, &mut confirm, &mut on_ev) => {
                match res {
                    Ok(_) => (None, false),
                    Err(e) => (Some(e.to_string()), false),
                }
            }
        };
        let _ = tx.send(BgMessage::TurnDone {
            session: sess,
            error,
            cancelled,
        });
    }));
}
