//! Application Use Case — satu siklus giliran agent (`run_turn`) tunggal untuk REPL, TUI, & Headless.

use crate::application::agent_session::AgentSession;
use crate::application::subagent::{
    run_readonly_subagent, run_worker_subagent, SubagentRole,
};
use crate::application::tool_registry::{
    execute_read_only_tool, execute_tool, is_read_only_tool, ToolAdapters,
};
use crate::domain::conversation::message::{
    count_user_turns, is_tool_error_output, parse_tool_arguments, rollback_turn_to,
    summarize_tool_args, ChatMessage, ToolCall,
};
use crate::domain::conversation::usage::{context_pressure, format_token_count, UsageRecord};
use crate::domain::policy::security::PermissionMode;
use crate::domain::ports::{
    BackgroundSubagentRequest, BackgroundSubagentSpawner, ConfirmFn, EventCallback, LlmPort,
    PendingResume, TurnEvent,
};
use anyhow::Result;
use futures_util::future::join_all;
use std::borrow::Cow;
use std::path::Path;
use std::time::Instant;

/// 0 = unlimited tool rounds by default.
pub const MAX_TOOL_ROUNDS: usize = 0;
const MAX_IDENTICAL_ERROR_STREAK: usize = 4;
const MAX_TOOL_RESULT_CHARS: usize = 40_000;

fn format_bg_tag(id: usize) -> String {
    if id >= 100 {
        format!("BG#{} (#{id})", id - 100)
    } else {
        format!("#{id}")
    }
}

/// Ambil argumen delegate_task (provider/model) dari argumen tool `subagent`.
fn subagent_delegate_args(args: &serde_json::Value) -> Option<(Option<String>, Option<String>)> {
    let p = args
        .get("provider")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let m = args
        .get("model")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if p.is_none() && m.is_none() {
        None
    } else {
        Some((p, m))
    }
}

fn handle_subagent_control_or_bg(
    args: &serde_json::Value,
    spawner: Option<&dyn BackgroundSubagentSpawner>,
    cwd: &Path,
    sandbox: bool,
    mode: PermissionMode,
) -> Option<Result<String, String>> {
    let action = args
        .get("action")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase());
    match action.as_deref() {
        Some("status") => {
            let list = spawner.map(|s| s.list_running()).unwrap_or_default();
            if list.is_empty() {
                return Some(Ok(
                    "Tidak ada background subagent yang sedang berjalan saat ini.".to_string(),
                ));
            }
            let lines = list
                .iter()
                .map(|b| format!("- {} [{}]: {}", format_bg_tag(b.id), b.role, b.task))
                .collect::<Vec<_>>()
                .join("\n");
            return Some(Ok(format!(
                "Background subagent yang sedang berjalan ({}):\n{}",
                list.len(),
                lines
            )));
        }
        Some("stop") => {
            let Some(sp) = spawner else {
                return Some(Ok(
                    "Tidak ada background subagent aktif untuk dihentikan.".to_string(),
                ));
            };
            let target_id = match args.get("id") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => {
                    let parsed = v.as_u64().map(|n| n as usize).or_else(|| {
                        v.as_str().and_then(|s| {
                            let clean = s
                                .trim()
                                .trim_start_matches("BG#")
                                .trim_start_matches("bg#")
                                .trim_start_matches('#');
                            clean.parse::<usize>().ok()
                        })
                    });
                    if parsed.is_none() {
                        return Some(Ok(
                            "ERROR: parameter `id` subagent harus berupa angka valid (contoh: 101 atau \"BG#1\")".to_string(),
                        ));
                    }
                    parsed
                }
            };
            return Some(match sp.stop(target_id) {
                Ok(ids) if ids.is_empty() => Ok(
                    "Tidak ada background subagent yang cocok / sedang berjalan.".to_string(),
                ),
                Ok(ids) => {
                    let tags = ids
                        .iter()
                        .map(|id| format_bg_tag(*id))
                        .collect::<Vec<_>>()
                        .join(", ");
                    Ok(format!(
                        "✓ Menghentikan {} background subagent: {tags}",
                        ids.len()
                    ))
                }
                Err(e) => Ok(format!("ERROR: gagal menghentikan subagent: {e}")),
            });
        }
        _ => {}
    }

    if args.get("background").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    let spawner = spawner?;
    let role = args
        .get("role")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("explorer")
        .to_string();
    let task = args
        .get("task")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if task.trim().is_empty() {
        return Some(Ok("ERROR: `task` subagent kosong".to_string()));
    }
    let skill = args
        .get("skill")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let provider = args
        .get("provider")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let model = args
        .get("model")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let req = BackgroundSubagentRequest {
        role: role.clone(),
        task,
        skill,
        cwd: cwd.to_path_buf(),
        sandbox,
        mode,
        provider,
        model,
    };
    let delegate_note = if req.provider.is_some() || req.model.is_some() {
        format!(
            " pada {}",
            req.provider.as_deref().unwrap_or("provider yang sama")
        )
    } else {
        String::new()
    };
    Some(match spawner.spawn(req) {
        Ok(id) => Ok(format!(
            "✓ Subagent {} [{role}]{delegate_note} berjalan di background. User tetap bisa mengirim prompt baru dan memantau progres live via Ctrl+O atau `/subagents`; hasilnya akan masuk otomatis saat selesai.",
            format_bg_tag(id)
        )),
        Err(e) => Ok(format!("ERROR: gagal menjalankan background subagent: {e}")),
    })
}

fn is_parallel_safe_call(call: &ToolCall, has_bg_spawner: bool) -> bool {
    if is_read_only_tool(&call.function.name) {
        return true;
    }
    if call.function.name == "subagent" {
        let args = parse_tool_arguments(&call.function.arguments);
        let action = args
            .get("action")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase());
        if matches!(action.as_deref(), Some("status" | "stop")) {
            return true;
        }
        if has_bg_spawner && args.get("background").and_then(|v| v.as_bool()) == Some(true) {
            return true;
        }
        let role = args
            .get("role")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("worker");
        return SubagentRole::parse(role).is_read_only();
    }
    false
}

pub struct TurnOutcome {
    pub converged: bool,
    pub rounds: usize,
}

pub async fn run_turn(
    session: &mut AgentSession,
    user_text: &str,
    stream: bool,
    auto_save: bool,
    confirm: ConfirmFn<'_>,
    on_event: EventCallback<'_>,
) -> Result<TurnOutcome> {
    // Auto-compact sebelum giliran baru dimulai agar `convo_len` checkpoint akurat untuk `/undo`
    let (_, _, pct) = context_pressure(&session.messages, &session.client.model());
    if pct >= session.auto_compact_pct && count_user_turns(&session.messages) > 3 {
        on_event(TurnEvent::Status(format!(
            "Konteks {pct}% penuh — memadatkan riwayat otomatis…"
        )));
        if let Ok(res) = session.compact("").await {
            if res.compacted {
                on_event(TurnEvent::Status(format!(
                    "Auto-compact selesai (~{} → ~{} tok)",
                    format_token_count(res.before_tokens),
                    format_token_count(res.after_tokens)
                )));
            }
        }
    }

    let convo_len = session.messages.len();
    if let Some(cp) = session.checkpoints.as_ref() {
        if let Ok(mut cp) = cp.lock() {
            cp.begin_turn(user_text, convo_len);
        }
    }
    session.messages.push(ChatMessage::user(user_text));

    let mut steered_log: Vec<String> = Vec::new();
    let outcome = run_turn_inner(
        session,
        stream,
        auto_save,
        confirm,
        &mut *on_event,
        &mut steered_log,
    )
    .await;
    if let Err(err_text) = &outcome {
        let err_text = err_text.to_string();
        rollback_turn_to(&mut session.messages, convo_len);
        // Steered message dari turn gagal dikembalikan ke antrean durable
        // (urutan asli dipertahankan) agar tidak hilang & bisa di-retry.
        if !steered_log.is_empty() {
            if let Ok(mut q) = session.steer_queue.lock() {
                for t in steered_log.iter().rev() {
                    q.push_front(t.clone());
                }
            }
        }
        // Auto-resume (P03 Fase 2c): turn gagal karena limit usage + provider
        // memberitahu waktu reset → simpan intent agar turn bisa dijalankan
        // ulang otomatis (survive restart via pending_resume.json).
        let is_limit = err_text.contains("429")
            || err_text.to_lowercase().contains("usage limit")
            || err_text.to_lowercase().contains("rate limit")
            || err_text.to_lowercase().contains("quota");
        if is_limit {
            if let Some(reset_ms) = session.client.last_usage_limit_reset() {
                if reset_ms > chrono::Utc::now().timestamp_millis() {
                    let pending = PendingResume {
                        session_id: session.id.clone(),
                        prompt: user_text.to_string(),
                        resume_at: reset_ms,
                        created_at: chrono::Utc::now().timestamp_millis(),
                    };
                    session.ports.config.save_pending_resume(&Some(pending));
                    let when = chrono::DateTime::from_timestamp_millis(reset_ms)
                        .map(|dt| dt.format("%H:%M").to_string())
                        .unwrap_or_else(|| "?".to_string());
                    on_event(TurnEvent::Status(format!(
                        "⏳ Limit usage tercapai — turn ini otomatis dilanjutkan pada {when} (intent tersimpan, survive restart)."
                    )));
                }
            }
        }
    }
    if let Some(cp) = session.checkpoints.as_ref() {
        if let Ok(mut cp) = cp.lock() {
            cp.commit_turn();
        }
    }
    outcome
}

async fn run_turn_inner(
    session: &mut AgentSession,
    stream: bool,
    auto_save: bool,
    confirm: ConfirmFn<'_>,
    on_event: EventCallback<'_>,
    steered_log: &mut Vec<String>,
) -> Result<TurnOutcome> {
    let max_rounds = session.max_rounds; // 0 = unlimited
    let mut last_err_sig = String::new();
    let mut same_err_streak: usize = 0;
    let mut round: usize = 0;

    loop {
        if max_rounds > 0 && round >= max_rounds {
            if auto_save {
                session.save(false);
            }
            on_event(TurnEvent::MaxRounds(max_rounds));
            return Ok(TurnOutcome {
                converged: false,
                rounds: max_rounds,
            });
        }
        let round_no = round + 1;
        round = round_no;

        // Auto-compact & steering prompt pengguna di sela giliran panjang.
        // Teks yang di-steer dicatat di `steered_log` agar bisa dikembalikan
        // ke antrean durable bila turn gagal & di-rollback.
        if round_no > 1 {
            let steered: Vec<String> = session
                .steer_queue
                .lock()
                .map(|mut q| q.drain(..).collect())
                .unwrap_or_default();
            for q in &steered {
                let trimmed = q.trim();
                if !trimmed.is_empty() {
                    steered_log.push(trimmed.to_string());
                    session.messages.push(ChatMessage::user(trimmed));
                    on_event(TurnEvent::SteeredUserMessage(trimmed.to_string()));
                }
            }

            let (_, _, mid_pct) = context_pressure(&session.messages, &session.client.model());
            if mid_pct >= session.auto_compact_pct && session.messages.len() > 24 {
                on_event(TurnEvent::Status(format!(
                    "Konteks {mid_pct}% penuh di ronde {round_no} — memadatkan riwayat otomatis…"
                )));
                if let Ok(res) = session.compact("").await {
                    if res.compacted {
                        on_event(TurnEvent::Status(format!(
                            "Auto-compact selesai (~{} → ~{} tok)",
                            format_token_count(res.before_tokens),
                            format_token_count(res.after_tokens)
                        )));
                    }
                }
            }
        }

        on_event(TurnEvent::RoundStart {
            round: round_no,
            max_rounds,
        });

        let tools = session.all_tools();
        let mut streamed_text = String::new();

        // Jika ada background subagent yang masih berjalan di TUI, sertakan daftarnya
        // secara sementara agar agent sadar & bisa merespons permintaan cek/hentikan subagent.
        let active_bg = if round_no == 1 {
            session
                .bg_subagent_spawner
                .as_deref()
                .map(|s| s.list_running())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let msg_view: Cow<'_, [ChatMessage]> = if !active_bg.is_empty() {
            let summary = active_bg
                .iter()
                .map(|b| format!("- {} [{}]: {}", format_bg_tag(b.id), b.role, b.task))
                .collect::<Vec<_>>()
                .join("\n");
            let mut enriched = session.messages.clone();
            enriched.push(ChatMessage::system(format!(
                "Runtime status — active background subagents right now:\n{summary}\n\
                If the user asks to inspect, pause, or stop a subagent, call tool `subagent` with `action: \"status\"` or `action: \"stop\"`."
            )));
            Cow::Owned(enriched)
        } else {
            Cow::Borrowed(&session.messages)
        };

        let (mut msg, usage) = {
            let mut relay = |ev: TurnEvent| {
                if let TurnEvent::ContentDelta(ref c) = ev {
                    streamed_text.push_str(c);
                }
                on_event(ev);
            };
            session
                .client
                .chat(&msg_view, Some(&tools), stream, Some(&mut relay))
                .await?
        };

        session.record_usage(usage);
        on_event(TurnEvent::Usage(usage));

        let mut valid_calls = msg
            .tool_calls
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|c| !c.function.name.is_empty())
            .collect::<Vec<_>>();

        for (ci, call) in valid_calls.iter_mut().enumerate() {
            if call.id.is_empty() {
                call.id = format!("call_{round_no}_{ci}");
            }
        }

        let has_tool_calls = !valid_calls.is_empty();
        if has_tool_calls {
            msg.tool_calls = Some(valid_calls.clone());
        }

        let assistant_content = msg.content.clone();
        session.messages.push(msg);
        on_event(TurnEvent::AssistantMessage {
            content: assistant_content,
            streamed_text,
            has_tool_calls,
        });

        if !has_tool_calls {
            if auto_save {
                session.save(false);
            }
            return Ok(TurnOutcome {
                converged: true,
                rounds: round_no,
            });
        }

        let round_sig: String = valid_calls
            .iter()
            .map(|c| format!("{}:{}", c.function.name, c.function.arguments))
            .collect::<Vec<_>>()
            .join("|");
        let mut round_all_errored = true;

        // Jalankan secara paralel bila semua call dalam ronde ini murni read-only (>1 call)
        let has_bg_spawner = session.bg_subagent_spawner.is_some();
        let all_read_only = valid_calls.len() > 1
            && valid_calls
                .iter()
                .all(|c| is_parallel_safe_call(c, has_bg_spawner));

        if all_read_only {
            let subagent_cnt = valid_calls
                .iter()
                .filter(|c| c.function.name == "subagent")
                .count();
            let status_msg = if subagent_cnt > 0 {
                format!(
                    "Menjalankan {subagent_cnt} subagent / {} tugas read-only paralel…",
                    valid_calls.len()
                )
            } else {
                format!(
                    "Menjalankan {} tool read-only paralel…",
                    valid_calls.len()
                )
            };
            on_event(TurnEvent::Status(status_msg));
            let mut sub_seq = 0usize;
            let prepared: Vec<(String, String, serde_json::Value, String, usize)> = valid_calls
                .iter()
                .map(|call| {
                    let name = call.function.name.clone();
                    let args = parse_tool_arguments(&call.function.arguments);
                    let summary = summarize_tool_args(&name, &args);
                    let sub_id = if name == "subagent" {
                        sub_seq += 1;
                        sub_seq
                    } else {
                        0
                    };
                    on_event(TurnEvent::ToolStart {
                        name: name.clone(),
                        summary: summary.clone(),
                        round: round_no,
                    });
                    (call.id.clone(), name, args, summary, sub_id)
                })
                .collect();

            let adapters = ToolAdapters {
                fs: session.ports.fs_tools.as_ref(),
                shell: session.ports.shell.as_ref(),
                skills: session.ports.skills.as_ref(),
                web: session.ports.web.as_ref(),
                mcp: session.mcp.as_deref(),
            };
            let adapters_ref = &adapters;
            let cwd = &session.cwd;
            let sandbox = session.sandbox;
            let mode = session.permission_mode;
            let client_ref = session.client.as_ref();
            let factory_ref = session.ports.llm_factory.as_ref();
            let ctx_ref = session.ports.project_context.as_ref();
            let bg_spawner = session.bg_subagent_spawner.as_deref();
            let ev_mutex = std::sync::Mutex::new(&mut *on_event);
            let futs = prepared.iter().map(|(_, name, args, _, sub_id)| {
                let ev_ref = &ev_mutex;
                let sub_id = *sub_id;
                async move {
                    let t0 = Instant::now();
                    let (res, sub_usage) = if name == "subagent" {
                        if let Some(handled) =
                            handle_subagent_control_or_bg(args, bg_spawner, cwd, sandbox, mode)
                        {
                            return (handled, UsageRecord::default(), t0.elapsed().as_millis() as u64);
                        }
                        let role_lbl = args
                            .get("role")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("explorer")
                            .to_string();
                        let task_lbl: String = args
                            .get("task")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .chars()
                            .take(44)
                            .collect();
                        let sub_cb = |s_round: usize, status: &str, detail: Option<&str>, done: bool, error: bool| {
                            if let Ok(mut cb) = ev_ref.lock() {
                                cb(TurnEvent::SubagentProgress {
                                    id: sub_id,
                                    role: role_lbl.clone(),
                                    task: task_lbl.clone(),
                                    round: s_round,
                                    status: status.to_string(),
                                    detail: detail.map(|s| s.to_string()),
                                    done,
                                    error,
                                });
                            }
                        };
                        // delegate_task: provider/model override untuk subagent paralel.
                        let sub_client: Option<std::sync::Arc<dyn LlmPort>> =
                            match subagent_delegate_args(args) {
                                Some((p, m)) => match factory_ref.create(p, m).await {
                                    Ok(c) => Some(c),
                                    Err(e) => {
                                        return (
                                            Err(format!("ERROR: delegate gagal: {e}")),
                                            UsageRecord::default(),
                                            t0.elapsed().as_millis() as u64,
                                        );
                                    }
                                },
                                None => None,
                            };
                        let client_used: &dyn LlmPort =
                            sub_client.as_deref().unwrap_or(client_ref);
                        run_readonly_subagent(
                            args,
                            cwd,
                            client_used,
                            ctx_ref,
                            adapters_ref,
                            mode,
                            Some(&sub_cb),
                        )
                        .await
                    } else {
                        (
                            execute_read_only_tool(name, args, cwd, false, adapters_ref).await,
                            UsageRecord::default(),
                        )
                    };
                    (res, sub_usage, t0.elapsed().as_millis() as u64)
                }
            });
            let results = join_all(futs).await;

            for ((call_id, name, _, summary, _), (res, sub_usage, duration_ms)) in
                prepared.into_iter().zip(results)
            {
                if sub_usage.total_tokens > 0 {
                    session.record_usage(sub_usage);
                    on_event(TurnEvent::Usage(sub_usage));
                }
                let (result_str, error) = match res {
                    Ok(s) => {
                        let is_err = is_tool_error_output(&s);
                        (s, is_err)
                    }
                    Err(e) => (format!("ERROR: {e}"), true),
                };
                if !error {
                    round_all_errored = false;
                }
                on_event(TurnEvent::ToolResult {
                    name,
                    summary,
                    result: result_str.clone(),
                    error,
                    duration_ms,
                });
                let clipped: String = result_str.chars().take(MAX_TOOL_RESULT_CHARS).collect();
                session.messages.push(ChatMessage::tool(call_id, clipped));
            }
        } else {
            for call in valid_calls {
                let name = call.function.name.clone();
                let args = parse_tool_arguments(&call.function.arguments);
                let summary = summarize_tool_args(&name, &args);
                on_event(TurnEvent::ToolStart {
                    name: name.clone(),
                    summary: summary.clone(),
                    round: round_no,
                });

                let t0 = Instant::now();
                let (res, sub_usage) = if let Some(bg_res) = (name == "subagent")
                    .then(|| {
                        handle_subagent_control_or_bg(
                            &args,
                            session.bg_subagent_spawner.as_deref(),
                            &session.cwd,
                            session.sandbox,
                            session.permission_mode,
                        )
                    })
                    .flatten()
                {
                    (bg_res, UsageRecord::default())
                } else {
                    let adapters = ToolAdapters {
                        fs: session.ports.fs_tools.as_ref(),
                        shell: session.ports.shell.as_ref(),
                        skills: session.ports.skills.as_ref(),
                        web: session.ports.web.as_ref(),
                        mcp: session.mcp.as_deref(),
                    };
                    // BG worker & foreground sama-sama snapshot sebelum tulis;
                    // Arc<Mutex> dipakai agar subagent background (tugas terpisah)
                    // tetap bisa menangkap file ke checkpoint turn induk.
                    let checkpoints = session.checkpoints.clone();
                    let mut before_write = move |p: &std::path::Path| {
                        if let Some(cp) = checkpoints.as_ref() {
                            if let Ok(mut cp) = cp.lock() {
                                cp.capture_file(p);
                            }
                        }
                    };
                    let tool_name_for_out = name.clone();
                    let ev_mutex = std::sync::Mutex::new(&mut *on_event);
                    let mut out_cb = |chunk: String| {
                        if let Ok(mut cb) = ev_mutex.lock() {
                            cb(TurnEvent::ToolOutput {
                                name: tool_name_for_out.clone(),
                                chunk,
                            });
                        }
                    };
                    if name == "subagent" {
                        let role_lbl = args
                            .get("role")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("worker")
                            .to_string();
                        let task_lbl: String = args
                            .get("task")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .chars()
                            .take(44)
                            .collect();
                        let sub_cb = |s_round: usize, status: &str, detail: Option<&str>, done: bool, error: bool| {
                            if let Ok(mut cb) = ev_mutex.lock() {
                                cb(TurnEvent::SubagentProgress {
                                    id: 1,
                                    role: role_lbl.clone(),
                                    task: task_lbl.clone(),
                                    round: s_round,
                                    status: status.to_string(),
                                    detail: detail.map(|s| s.to_string()),
                                    done,
                                    error,
                                });
                            }
                        };
                        // delegate_task: provider/model override → client LLM khusus child;
                        // tanpa override → client sesi induk.
                        let delegate: Result<Option<std::sync::Arc<dyn LlmPort>>, String> =
                            match subagent_delegate_args(&args) {
                                Some((p, m)) => session
                                    .delegate_client(p.as_deref(), m.as_deref())
                                    .await
                                    .map_err(|e| format!("ERROR: delegate gagal: {e}")),
                                None => Ok(None),
                            };
                        match delegate {
                            Err(msg) => (Err(msg), UsageRecord::default()),
                            Ok(sub_client) => {
                                let client_ref: &dyn LlmPort = sub_client
                                    .as_deref()
                                    .unwrap_or_else(|| session.client.as_ref());
                                run_worker_subagent(
                                    &args,
                                    &session.cwd,
                                    session.sandbox,
                                    &session.permissions,
                                    session.permission_mode,
                                    client_ref,
                                    session.ports.project_context.as_ref(),
                                    &adapters,
                                    confirm,
                                    Some(&mut before_write),
                                    Some(&mut out_cb),
                                    Some(&sub_cb),
                                )
                                .await
                            }
                        }
                    } else {
                        (
                            execute_tool(
                                &name,
                                &args,
                                &session.cwd,
                                session.sandbox,
                                false,
                                &session.permissions,
                                session.permission_mode,
                                &adapters,
                                confirm,
                                Some(&mut before_write),
                                Some(&mut out_cb),
                            )
                            .await,
                            UsageRecord::default(),
                        )
                    }
                };

                if sub_usage.total_tokens > 0 {
                    session.record_usage(sub_usage);
                    on_event(TurnEvent::Usage(sub_usage));
                }

                let duration_ms = t0.elapsed().as_millis() as u64;
                let (result_str, error) = match res {
                    Ok(s) => {
                        let is_err = is_tool_error_output(&s);
                        (s, is_err)
                    }
                    Err(e) => (format!("ERROR: {e}"), true),
                };

                if !error {
                    round_all_errored = false;
                }
                on_event(TurnEvent::ToolResult {
                    name,
                    summary,
                    result: result_str.clone(),
                    error,
                    duration_ms,
                });

                let clipped: String = result_str.chars().take(MAX_TOOL_RESULT_CHARS).collect();
                session.messages.push(ChatMessage::tool(call.id, clipped));
            }
        }

        if round_all_errored {
            if round_sig == last_err_sig {
                same_err_streak += 1;
            } else {
                last_err_sig = round_sig;
                same_err_streak = 1;
            }
            if same_err_streak >= MAX_IDENTICAL_ERROR_STREAK {
                on_event(TurnEvent::Status(format!(
                    "Dihentikan otomatis: tool gagal {same_err_streak}x berturut-turut dengan argumen identik"
                )));
                if auto_save {
                    session.save(false);
                }
                return Ok(TurnOutcome {
                    converged: false,
                    rounds: round_no,
                });
            }
        } else {
            last_err_sig.clear();
            same_err_streak = 0;
        }
    }
}
