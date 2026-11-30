//! Application Use Case — Subagent terisolasi (`explorer`, `reviewer`, `worker`) dengan jendela konteks mandiri.
//!
//! Mendukung:
//!   - Eksekusi paralel via `join_all` untuk subagent read-only (`explorer` & `reviewer`)
//!   - Eksekusi penuh dengan checkpoint, permission, sandbox, & auto-compact untuk subagent `worker`
//!   - Pencegahan rekursi (subagent tidak memiliki tool `subagent`)
//!   - Akumulasi pemakaian token (`UsageRecord`) kembali ke sesi induk

use crate::application::build_system_prompt::build_system_with_active;
use crate::application::compact_history::compact_messages;
use crate::application::tool_registry::{
    execute_read_only_tool, execute_tool, is_read_only_tool, subagent_tool_defs, ToolAdapters,
};
use crate::domain::conversation::message::{
    parse_tool_arguments, summarize_tool_args, ChatMessage, ToolCall,
};
use crate::domain::conversation::usage::{context_pressure, UsageRecord};
use crate::domain::policy::security::PermissionRules;
use crate::domain::ports::{
    BeforeWriteFn, ConfirmFn, LlmPort, OutputFn, ProjectContextPort, SkillRepoPort,
};
use futures_util::future::join_all;
use serde_json::Value;
use std::path::Path;

const SUBAGENT_MAX_TOOL_CHARS: usize = 30_000;
const SUBAGENT_ERR_STREAK_CAP: usize = 4;
const SUBAGENT_COMPACT_PCT: u8 = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubagentRole {
    Explorer,
    Reviewer,
    Worker,
}

impl SubagentRole {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_lowercase().as_str() {
            "explorer" | "explore" | "scout" | "research" | "researcher" => Self::Explorer,
            "reviewer" | "review" | "auditor" | "security" => Self::Reviewer,
            _ => Self::Worker,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Explorer => "explorer",
            Self::Reviewer => "reviewer",
            Self::Worker => "worker",
        }
    }

    pub fn is_read_only(self) -> bool {
        matches!(self, Self::Explorer | Self::Reviewer)
    }

    fn role_directive(self) -> &'static str {
        match self {
            Self::Explorer => {
                "You are a fast read-only EXPLORER subagent. Map files, symbols, architecture, and facts accurately with exact `file:line` references, then return a concise, high-signal report to the parent agent."
            }
            Self::Reviewer => {
                "You are a rigorous read-only REVIEWER subagent. Audit code/diffs for correctness bugs, edge cases, concurrency hazards, and security issues with exact `file:line` evidence, then return a concise prioritized report."
            }
            Self::Worker => {
                "You are a focused WORKER subagent. Implement, verify, and test your assigned subtask completely inside the workspace, then return a concise summary of files changed and verification results."
            }
        }
    }
}

pub fn is_parallel_subagent_args(args: &Value) -> bool {
    let role = args.get("role").and_then(|v| v.as_str()).unwrap_or("worker");
    SubagentRole::parse(role).is_read_only()
}

fn add_usage(acc: &mut UsageRecord, delta: UsageRecord) {
    acc.prompt_tokens += delta.prompt_tokens;
    acc.completion_tokens += delta.completion_tokens;
    acc.total_tokens += delta.total_tokens;
    acc.estimated = acc.estimated || delta.estimated;
}

fn init_subagent(
    args: &Value,
    default_role: &str,
    cwd: &Path,
    project_context: &dyn ProjectContextPort,
    skills_repo: &dyn SkillRepoPort,
) -> std::result::Result<(SubagentRole, Vec<ChatMessage>), String> {
    let task = args.get("task").and_then(|v| v.as_str()).unwrap_or("").trim();
    if task.is_empty() {
        return Err("ERROR: subagent `task` must be a non-empty string".to_string());
    }
    let role = SubagentRole::parse(args.get("role").and_then(|v| v.as_str()).unwrap_or(default_role));
    let skill_opt = args.get("skill").and_then(|v| v.as_str());

    let mut active = Vec::new();
    if let Some(sk) = skill_opt.map(str::trim).filter(|s| !s.is_empty()) {
        if skills_repo.load(cwd, sk).is_some() {
            active.push(sk.to_string());
        }
    } else {
        match role {
            SubagentRole::Explorer => active.push("codebase-scout".to_string()),
            SubagentRole::Reviewer => active.push("code-review".to_string()),
            SubagentRole::Worker => {}
        }
    }

    let base = build_system_with_active(cwd, project_context, skills_repo, &active);
    let sys = format!("{}\n\nSubagent role:\n{}", base, role.role_directive());
    Ok((role, vec![ChatMessage::system(sys), ChatMessage::user(task)]))
}

fn format_subagent_done(role: SubagentRole, rounds: usize, content: Option<String>) -> String {
    let text = content.unwrap_or_default().trim().to_string();
    let header = format!("[subagent:{} selesai dalam {rounds} ronde]", role.as_str());
    if text.is_empty() {
        format!("{header}\n(tidak ada output teks)")
    } else {
        format!("{header}\n{text}")
    }
}

fn normalize_subagent_calls(mut calls: Vec<ToolCall>, prefix: &str, round: usize) -> Vec<ToolCall> {
    calls.retain(|c| !c.function.name.is_empty());
    for (i, c) in calls.iter_mut().enumerate() {
        if c.id.is_empty() {
            c.id = format!("{prefix}_{round}_{i}");
        }
    }
    calls
}

fn update_error_streak(
    all_err: bool,
    sig: String,
    last_err_sig: &mut String,
    err_streak: &mut usize,
) -> bool {
    if !all_err {
        last_err_sig.clear();
        *err_streak = 0;
        return false;
    }
    if sig == *last_err_sig {
        *err_streak += 1;
    } else {
        *last_err_sig = sig;
        *err_streak = 1;
    }
    *err_streak >= SUBAGENT_ERR_STREAK_CAP
}

fn build_round_sig(calls: &[ToolCall]) -> String {
    calls
        .iter()
        .map(|c| format!("{}:{}", c.function.name, c.function.arguments))
        .collect::<Vec<_>>()
        .join("|")
}

async fn maybe_compact_subagent(
    client: &dyn LlmPort,
    messages: &mut Vec<ChatMessage>,
    total_usage: &mut UsageRecord,
) {
    if messages.len() <= 24 {
        return;
    }
    let (_, _, pct) = context_pressure(messages, &client.model());
    if pct >= SUBAGENT_COMPACT_PCT {
        if let Ok(res) = compact_messages(client, messages, "", 2).await {
            if let Some(u) = res.usage {
                add_usage(total_usage, u);
            }
        }
    }
}

/// Jalankan subagent read-only (`explorer` / `reviewer`) — aman dipanggil paralel via `join_all`.
pub async fn run_readonly_subagent(
    args: &Value,
    cwd: &Path,
    client: &dyn LlmPort,
    project_context: &dyn ProjectContextPort,
    adapters: &ToolAdapters<'_>,
) -> (Result<String, String>, UsageRecord) {
    let mut total_usage = UsageRecord::default();
    let (role, mut messages) =
        match init_subagent(args, "explorer", cwd, project_context, adapters.skills) {
            Ok(v) => v,
            Err(e) => return (Ok(e), total_usage),
        };
    let tools = subagent_tool_defs(true, None);
    let mut last_err_sig = String::new();
    let mut err_streak = 0usize;
    let mut round = 0usize;

    loop {
        round += 1;
        maybe_compact_subagent(client, &mut messages, &mut total_usage).await;

        let (mut msg, usage) = match client.chat(&messages, Some(&tools), false, None).await {
            Ok(pair) => pair,
            Err(e) => {
                return (
                    Ok(format!("ERROR: subagent [{}] failed: {e}", role.as_str())),
                    total_usage,
                );
            }
        };
        add_usage(&mut total_usage, usage);

        let calls = normalize_subagent_calls(
            msg.tool_calls.take().unwrap_or_default(),
            "sub",
            round,
        );
        if calls.is_empty() {
            return (Ok(format_subagent_done(role, round, msg.content)), total_usage);
        }

        msg.tool_calls = Some(calls.clone());
        messages.push(msg);

        let sig = build_round_sig(&calls);
        let futs = calls.iter().map(|c| {
            let parsed = parse_tool_arguments(&c.function.arguments);
            async move {
                if !is_read_only_tool(&c.function.name) {
                    Ok(format!(
                        "ERROR: tool `{}` is not allowed in read-only `{}` subagent",
                        c.function.name,
                        role.as_str()
                    ))
                } else {
                    execute_read_only_tool(&c.function.name, &parsed, cwd, false, adapters).await
                }
            }
        });
        let results = join_all(futs).await;

        let mut all_err = true;
        for (call, res) in calls.into_iter().zip(results) {
            let out = res.unwrap_or_else(|e| format!("ERROR: {e}"));
            if !out.starts_with("ERROR:") {
                all_err = false;
            }
            let clipped: String = out.chars().take(SUBAGENT_MAX_TOOL_CHARS).collect();
            messages.push(ChatMessage::tool(call.id, clipped));
        }

        if update_error_streak(all_err, sig, &mut last_err_sig, &mut err_streak) {
            return (
                Ok(format!(
                    "ERROR: subagent [{}] dihentikan karena error identik {err_streak}x berturut-turut",
                    role.as_str()
                )),
                total_usage,
            );
        }
    }
}

/// Jalankan subagent `worker` penuh (mendukung write/edit/bash, checkpoint, permission, & live output).
#[allow(clippy::too_many_arguments)]
pub async fn run_worker_subagent(
    args: &Value,
    cwd: &Path,
    sandbox: bool,
    permissions: &PermissionRules,
    client: &dyn LlmPort,
    project_context: &dyn ProjectContextPort,
    adapters: &ToolAdapters<'_>,
    confirm: ConfirmFn<'_>,
    mut on_before_write: Option<BeforeWriteFn<'_>>,
    mut on_output: Option<OutputFn<'_>>,
) -> (Result<String, String>, UsageRecord) {
    let mut total_usage = UsageRecord::default();
    let (role, mut messages) =
        match init_subagent(args, "worker", cwd, project_context, adapters.skills) {
            Ok(v) => v,
            Err(e) => return (Ok(e), total_usage),
        };
    if role.is_read_only() {
        return run_readonly_subagent(args, cwd, client, project_context, adapters).await;
    }

    let tools = subagent_tool_defs(false, adapters.mcp);
    let mut last_err_sig = String::new();
    let mut err_streak = 0usize;
    let mut round = 0usize;

    loop {
        round += 1;
        maybe_compact_subagent(client, &mut messages, &mut total_usage).await;

        if let Some(cb) = on_output.as_mut() {
            cb(format!("▸ [subagent:{} ronde {round}] berpikir…\n", role.as_str()));
        }

        let (mut msg, usage) = match client.chat(&messages, Some(&tools), false, None).await {
            Ok(pair) => pair,
            Err(e) => {
                return (
                    Ok(format!("ERROR: subagent [{}] failed: {e}", role.as_str())),
                    total_usage,
                );
            }
        };
        add_usage(&mut total_usage, usage);

        let calls = normalize_subagent_calls(
            msg.tool_calls.take().unwrap_or_default(),
            "subw",
            round,
        );
        if calls.is_empty() {
            return (Ok(format_subagent_done(role, round, msg.content)), total_usage);
        }

        msg.tool_calls = Some(calls.clone());
        messages.push(msg);

        let sig = build_round_sig(&calls);
        let mut all_err = true;

        for call in calls {
            let parsed = parse_tool_arguments(&call.function.arguments);
            let sum = summarize_tool_args(&call.function.name, &parsed);
            if let Some(cb) = on_output.as_mut() {
                cb(format!("  ⚙ {} {}\n", call.function.name, sum));
            }

            let has_bw = on_before_write.is_some();
            let has_out = on_output.is_some();
            let mut bw_wrapper = |p: &Path| {
                if let Some(ref mut cb) = on_before_write {
                    cb(p);
                }
            };
            let mut out_wrapper = |chunk: String| {
                if let Some(ref mut cb) = on_output {
                    cb(chunk);
                }
            };
            let bw = if has_bw {
                Some(&mut bw_wrapper as BeforeWriteFn<'_>)
            } else {
                None
            };
            let out_cb = if has_out {
                Some(&mut out_wrapper as OutputFn<'_>)
            } else {
                None
            };
            let res = execute_tool(
                &call.function.name,
                &parsed,
                cwd,
                sandbox,
                false,
                permissions,
                adapters,
                confirm,
                bw,
                out_cb,
            )
            .await;

            let out = res.unwrap_or_else(|e| format!("ERROR: {e}"));
            if !out.starts_with("ERROR:") {
                all_err = false;
            }
            let clipped: String = out.chars().take(SUBAGENT_MAX_TOOL_CHARS).collect();
            messages.push(ChatMessage::tool(call.id, clipped));
        }

        if update_error_streak(all_err, sig, &mut last_err_sig, &mut err_streak) {
            return (
                Ok(format!(
                    "ERROR: subagent [{}] dihentikan karena error identik {err_streak}x berturut-turut",
                    role.as_str()
                )),
                total_usage,
            );
        }
    }
}
