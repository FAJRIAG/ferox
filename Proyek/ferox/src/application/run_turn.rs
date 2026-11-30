//! Application Use Case — satu siklus giliran agent (`run_turn`) tunggal untuk REPL, TUI, & Headless.

use crate::application::agent_session::AgentSession;
use crate::application::tool_registry::{
    execute_read_only_tool, execute_tool, is_read_only_tool, ToolAdapters,
};
use crate::domain::conversation::message::{
    count_user_turns, parse_tool_arguments, rollback_failed_turn, summarize_tool_args, ChatMessage,
};
use crate::domain::conversation::usage::{context_pressure, format_token_count};
use crate::domain::ports::{ConfirmFn, EventCallback, TurnEvent};
use anyhow::Result;
use futures_util::future::join_all;
use std::time::Instant;

pub const MAX_TOOL_ROUNDS: usize = 25;
const MAX_TOOL_RESULT_CHARS: usize = 40_000;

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
    let convo_len = session.messages.len();
    if let Some(cp) = session.checkpoints.as_mut() {
        cp.begin_turn(user_text, convo_len);
    }
    session.messages.push(ChatMessage::user(user_text));

    let outcome = run_turn_inner(session, stream, auto_save, confirm, &mut *on_event).await;
    if outcome.is_err() {
        rollback_failed_turn(&mut session.messages);
    }
    if let Some(cp) = session.checkpoints.as_mut() {
        cp.commit_turn();
    }
    outcome
}

async fn run_turn_inner(
    session: &mut AgentSession,
    stream: bool,
    auto_save: bool,
    confirm: ConfirmFn<'_>,
    on_event: EventCallback<'_>,
) -> Result<TurnOutcome> {
    // Auto-compact otomatis sebelum ronde pertama jika konteks mendekati batas window model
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

    for round in 0..MAX_TOOL_ROUNDS {
        let round_no = round + 1;
        on_event(TurnEvent::RoundStart {
            round: round_no,
            max_rounds: MAX_TOOL_ROUNDS,
        });

        let tools = session.all_tools();
        let mut streamed_text = String::new();

        let (mut msg, usage) = {
            let mut relay = |ev: TurnEvent| {
                if let TurnEvent::ContentDelta(ref c) = ev {
                    streamed_text.push_str(c);
                }
                on_event(ev);
            };
            session
                .client
                .chat(&session.messages, Some(&tools), stream, Some(&mut relay))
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

        // Jalankan secara paralel bila semua tool dalam ronde ini murni read-only (>1 call)
        let all_read_only = valid_calls.len() > 1
            && valid_calls
                .iter()
                .all(|c| is_read_only_tool(&c.function.name));

        if all_read_only {
            on_event(TurnEvent::Status(format!(
                "Menjalankan {} tool read-only paralel…",
                valid_calls.len()
            )));
            let prepared: Vec<(String, String, serde_json::Value, String)> = valid_calls
                .iter()
                .map(|call| {
                    let name = call.function.name.clone();
                    let args = parse_tool_arguments(&call.function.arguments);
                    let summary = summarize_tool_args(&name, &args);
                    on_event(TurnEvent::ToolStart {
                        name: name.clone(),
                        summary: summary.clone(),
                        round: round_no,
                    });
                    (call.id.clone(), name, args, summary)
                })
                .collect();

            let adapters = ToolAdapters {
                fs: session.ports.fs_tools.as_ref(),
                shell: session.ports.shell.as_ref(),
                skills: session.ports.skills.as_ref(),
                web: session.ports.web.as_ref(),
                mcp: session.mcp.as_deref(),
            };
            let cwd = &session.cwd;
            let futs = prepared.iter().map(|(_, name, args, _)| async {
                let t0 = Instant::now();
                let res = execute_read_only_tool(name, args, cwd, false, &adapters).await;
                (res, t0.elapsed().as_millis() as u64)
            });
            let results = join_all(futs).await;

            for ((call_id, name, _, summary), (res, duration_ms)) in
                prepared.into_iter().zip(results)
            {
                let (result_str, error) = match res {
                    Ok(s) => {
                        let is_err = s.starts_with("ERROR:");
                        (s, is_err)
                    }
                    Err(e) => (format!("ERROR: {e}"), true),
                };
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
            continue;
        }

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
            let res = {
                let adapters = ToolAdapters {
                    fs: session.ports.fs_tools.as_ref(),
                    shell: session.ports.shell.as_ref(),
                    skills: session.ports.skills.as_ref(),
                    web: session.ports.web.as_ref(),
                    mcp: session.mcp.as_deref(),
                };
                let checkpoints = &mut session.checkpoints;
                let mut before_write = |p: &std::path::Path| {
                    if let Some(cp) = checkpoints.as_mut() {
                        cp.capture_file(p);
                    }
                };
                let tool_name_for_out = name.clone();
                let mut out_cb = |chunk: String| {
                    on_event(TurnEvent::ToolOutput {
                        name: tool_name_for_out.clone(),
                        chunk,
                    });
                };
                execute_tool(
                    &name,
                    &args,
                    &session.cwd,
                    session.sandbox,
                    false,
                    &session.permissions,
                    &adapters,
                    confirm,
                    Some(&mut before_write),
                    Some(&mut out_cb),
                )
                .await
            };

            let duration_ms = t0.elapsed().as_millis() as u64;
            let (result_str, error) = match res {
                Ok(s) => {
                    let is_err = s.starts_with("ERROR:");
                    (s, is_err)
                }
                Err(e) => (format!("ERROR: {e}"), true),
            };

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

    if auto_save {
        session.save(false);
    }
    on_event(TurnEvent::MaxRounds(MAX_TOOL_ROUNDS));
    Ok(TurnOutcome {
        converged: false,
        rounds: MAX_TOOL_ROUNDS,
    })
}
