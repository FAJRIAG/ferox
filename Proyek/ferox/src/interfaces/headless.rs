//! Interface Headless — delivery adapter sekali jalan (`ferox -p "..."`).
//!
//! Jawaban final ditulis ke stdout, progres & log eksekusi tool ke stderr (aman untuk pipe).

use crate::application::run_turn::run_turn;
use crate::domain::ports::{LlmPort, TurnEvent};
use crate::interfaces::cli::container::create_agent_session;
use anyhow::Result;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;

pub async fn run_headless(
    client: Arc<dyn LlmPort>,
    cwd: PathBuf,
    prompt: &str,
    yes: bool,
    no_stream: bool,
    sandbox: bool,
) -> Result<()> {
    let mut session = create_agent_session(client, cwd, sandbox, false).await;

    let mut confirm = |q: String| {
        let auto_yes = yes;
        Box::pin(async move {
            if !auto_yes {
                let flat = q.replace('\n', " ");
                eprintln!("\x1b[33mSKIPPED (needs --yes): {flat}\x1b[0m");
                false
            } else {
                true
            }
        }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>
    };

    let mut streamed = false;
    let mut on_event = |ev: TurnEvent| match ev {
        TurnEvent::RoundStart { round, max_rounds } => {
            if max_rounds == 0 {
                eprintln!("\x1b[2m  … ronde {round}\x1b[0m");
            } else {
                eprintln!("\x1b[2m  … ronde {round}/{max_rounds}\x1b[0m");
            }
        }
        TurnEvent::Status(msg) => {
            eprintln!("\x1b[33m  ↻ {msg}\x1b[0m");
        }
        TurnEvent::ContentDelta(t) => {
            streamed = true;
            let _ = io::stdout().write_all(t.as_bytes());
            let _ = io::stdout().flush();
        }
        TurnEvent::AssistantMessage {
            content,
            has_tool_calls,
            ..
        } => {
            if streamed {
                println!();
                streamed = false;
            } else if !has_tool_calls {
                if let Some(text) = content.filter(|s| !s.is_empty()) {
                    println!("{text}");
                }
            }
        }
        TurnEvent::ToolStart { name, summary, .. } => {
            eprintln!("\x1b[2m  ⚙ {name} {summary}\x1b[0m");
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
            let color = if done && error {
                "\x1b[31m"
            } else if done {
                "\x1b[32m"
            } else {
                "\x1b[36m"
            };
            eprintln!("{color}  ↳ [subagent #{id} · {role} r{round}] {status}\x1b[0m");
        }
        TurnEvent::ToolResult {
            name,
            error,
            duration_ms,
            ..
        } => {
            let dur = format_dur(duration_ms);
            if error {
                eprintln!("\x1b[31m  ✗ {name} ({dur})\x1b[0m");
            } else {
                eprintln!("\x1b[2m  ✓ {name} ({dur})\x1b[0m");
            }
        }
        TurnEvent::MaxRounds(max) => {
            eprintln!("\x1b[33m⏸ Mencapai batas {max} langkah tool dalam 1 giliran\x1b[0m");
        }
        _ => {}
    };

    let res = run_turn(&mut session, prompt, !no_stream, false, &mut confirm, &mut on_event).await;
    session.close();
    res?;
    Ok(())
}

fn format_dur(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.1}s", ms as f64 / 1000.0)
    }
}
