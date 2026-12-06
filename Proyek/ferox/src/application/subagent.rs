//! Application Use Case — Subagent terisolasi (`explorer`, `reviewer`, `worker`) dengan jendela konteks mandiri.
//!
//! Mendukung:
//!   - Eksekusi paralel via `join_all` untuk subagent read-only (`explorer` & `reviewer`)
//!   - Eksekusi penuh dengan checkpoint, permission, sandbox, & auto-compact untuk subagent `worker`
//!   - Pencegahan rekursi (subagent tidak memiliki tool `subagent`)
//!   - Akumulasi pemakaian token (`UsageRecord`) kembali ke sesi induk

use crate::application::build_system_prompt::build_system_with_options;
use crate::application::compact_history::compact_messages;
use crate::application::tool_registry::{
    execute_read_only_tool, execute_tool, is_read_only_tool, subagent_tool_defs, ToolAdapters,
};
use crate::domain::conversation::message::{
    is_tool_error_output, parse_tool_arguments, summarize_tool_args, ChatMessage, ToolCall,
};
use crate::domain::conversation::usage::{context_pressure, UsageRecord};
use crate::domain::policy::security::{PermissionMode, PermissionRules};
use crate::domain::ports::{
    BeforeWriteFn, ConfirmFn, LlmPort, OutputFn, ProjectContextPort, SkillRepoPort, TurnEvent,
};
use futures_util::future::join_all;
use serde_json::Value;
use std::path::Path;

const SUBAGENT_MAX_TOOL_CHARS: usize = 30_000;
const SUBAGENT_ERR_STREAK_CAP: usize = 4;
const SUBAGENT_COMPACT_PCT: u8 = 80;
/// Cap ronde keras: model yang salah arah tapi tidak pernah error identik
/// tidak boleh membakar token tanpa henti.
const SUBAGENT_MAX_ROUNDS: usize = 40;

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
                "You are a fast read-only EXPLORER subagent. Obey every constraint in the assigned task strictly. Batch related `list_dir`, `glob`, `grep`, and `read_file` calls in parallel so focused repo exploration finishes cleanly in ~3-8 rounds. Cite exact `file:line` references, then return a concise, high-signal report to the parent agent."
            }
            Self::Reviewer => {
                "You are a rigorous read-only REVIEWER subagent. Obey every constraint in the assigned task strictly. Audit code/diffs for correctness bugs, edge cases, concurrency hazards, and security issues with exact `file:line` evidence, then return a concise prioritized report."
            }
            Self::Worker => {
                "You are a focused WORKER subagent. Obey every explicit constraint, negative rule, and tech-stack choice in the assigned task strictly. Implement, verify, and test your assigned subtask completely inside the workspace without substituting unrequested approaches, then return a concise summary of files changed and verification results."
            }
        }
    }
}

pub fn is_parallel_subagent_args(args: &Value) -> bool {
    let action = args
        .get("action")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase());
    if matches!(action.as_deref(), Some("status" | "stop")) {
        return true;
    }
    if args.get("background").and_then(|v| v.as_bool()) == Some(true) {
        return true;
    }
    let role = args
        .get("role")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("worker");
    SubagentRole::parse(role).is_read_only()
}

fn add_usage(acc: &mut UsageRecord, delta: UsageRecord) {
    acc.prompt_tokens += delta.prompt_tokens;
    acc.completion_tokens += delta.completion_tokens;
    acc.total_tokens += delta.total_tokens;
    acc.estimated = acc.estimated || delta.estimated;
}

/// Callback progres subagent: `(round, live_status, permanent_log_detail, done, error)`.
pub type SubagentProgressFn<'a> =
    &'a (dyn Fn(usize, &str, Option<&str>, bool, bool) + Send + Sync);

fn emit_sub_progress(
    cb: Option<SubagentProgressFn<'_>>,
    round: usize,
    status: &str,
    detail: Option<&str>,
    done: bool,
    error: bool,
) {
    if let Some(f) = cb {
        f(round, status, detail, done, error);
    }
}

fn brief_tool_preview(out: &str) -> String {
    let first = out.lines().find(|l| !l.trim().is_empty()).unwrap_or("(kosong)").trim();
    let clip: String = first.chars().take(60).collect();
    let line_cnt = out.lines().count();
    if line_cnt > 1 {
        format!("{clip} ({line_cnt} brs)")
    } else {
        clip
    }
}

async fn subagent_chat(
    client: &dyn LlmPort,
    messages: &[ChatMessage],
    tools: &[Value],
    progress: Option<SubagentProgressFn<'_>>,
    round: usize,
) -> anyhow::Result<(ChatMessage, UsageRecord)> {
    let Some(cb) = progress else {
        return client.chat(messages, Some(tools), false, None).await;
    };
    let mut reason_buf = String::new();
    let mut text_buf = String::new();
    let mut last_tick = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_millis(200))
        .unwrap_or_else(std::time::Instant::now);
    let mut announced_tool = false;
    let mut on_chat = |ev: TurnEvent| match ev {
        TurnEvent::ReasoningDelta(chunk) => {
            reason_buf.push_str(&chunk);
            if reason_buf.len() > 2048 {
                let drop_at = reason_buf.len() - 1024;
                if let Some((b, _)) = reason_buf.char_indices().find(|(i, _)| *i >= drop_at) {
                    reason_buf.drain(..b);
                }
            }
            if last_tick.elapsed() >= std::time::Duration::from_millis(120) {
                let tail: String = reason_buf
                    .lines()
                    .last()
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .rev()
                    .take(56)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                if !tail.is_empty() {
                    cb(round, &format!("💭 {tail}"), None, false, false);
                    last_tick = std::time::Instant::now();
                }
            }
        }
        TurnEvent::ContentDelta(chunk) => {
            text_buf.push_str(&chunk);
            if text_buf.len() > 2048 {
                let drop_at = text_buf.len() - 1024;
                if let Some((b, _)) = text_buf.char_indices().find(|(i, _)| *i >= drop_at) {
                    text_buf.drain(..b);
                }
            }
            if last_tick.elapsed() >= std::time::Duration::from_millis(120) {
                let tail: String = text_buf
                    .lines()
                    .last()
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .rev()
                    .take(56)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                if !tail.is_empty() {
                    cb(round, &format!("✍ {tail}"), None, false, false);
                    last_tick = std::time::Instant::now();
                }
            }
        }
        TurnEvent::ToolCallDelta { name, .. } if !announced_tool && !name.is_empty() => {
            announced_tool = true;
            cb(round, &format!("menyiapkan tool {name}…"), None, false, false);
        }
        _ => {}
    };
    client.chat(messages, Some(tools), true, Some(&mut on_chat)).await
}

fn summarize_calls_brief(calls: &[ToolCall]) -> String {
    let parts: Vec<String> = calls
        .iter()
        .take(3)
        .map(|c| {
            let parsed = parse_tool_arguments(&c.function.arguments);
            let sum = summarize_tool_args(&c.function.name, &parsed);
            let clip: String = sum.chars().take(28).collect();
            if clip.is_empty() {
                c.function.name.clone()
            } else {
                format!("{} {clip}", c.function.name)
            }
        })
        .collect();
    let suffix = if calls.len() > 3 {
        format!(" (+{})", calls.len() - 3)
    } else {
        String::new()
    };
    format!("{}{}", parts.join(", "), suffix)
}

#[allow(dead_code)]
fn add_usage_and_compact_notice(
    compacted: bool,
    cb: Option<SubagentProgressFn<'_>>,
    round: usize,
) {
    if compacted {
        emit_sub_progress(cb, round, "auto-compact konteks…", None, false, false);
    }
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
    let raw_role = args
        .get("role")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_role);
    let role = SubagentRole::parse(raw_role);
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

    let base = build_system_with_options(cwd, project_context, skills_repo, &active, false);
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
) -> bool {
    if messages.len() <= 24 {
        return false;
    }
    let (_, _, pct) = context_pressure(messages, &client.model());
    if pct >= SUBAGENT_COMPACT_PCT {
        if let Ok(res) = compact_messages(client, messages, "", 2).await {
            if let Some(u) = res.usage {
                add_usage(total_usage, u);
            }
            return res.compacted;
        }
    }
    false
}

/// Jalankan subagent read-only (`explorer` / `reviewer`) — aman dipanggil paralel via `join_all`.
pub async fn run_readonly_subagent(
    args: &Value,
    cwd: &Path,
    client: &dyn LlmPort,
    project_context: &dyn ProjectContextPort,
    adapters: &ToolAdapters<'_>,
    _mode: PermissionMode,
    progress: Option<SubagentProgressFn<'_>>,
) -> (Result<String, String>, UsageRecord) {
    let mut total_usage = UsageRecord::default();
    let (role, mut messages) =
        match init_subagent(args, "explorer", cwd, project_context, adapters.skills) {
            Ok(v) => v,
            Err(e) => {
                emit_sub_progress(progress, 0, &e, Some(&e), true, true);
                return (Ok(e), total_usage);
            }
        };
    emit_sub_progress(progress, 0, "memulai…", Some("▶ subagent dimulai"), false, false);
    let tools = subagent_tool_defs(true, None);
    let mut last_err_sig = String::new();
    let mut err_streak = 0usize;
    let mut round = 0usize;

    loop {
        round += 1;
        if round > SUBAGENT_MAX_ROUNDS {
            let stop = format!(
                "Subagent [{}] berhenti: cap {SUBAGENT_MAX_ROUNDS} ronde tercapai tanpa penyelesaian tugas.",
                role.as_str()
            );
            emit_sub_progress(progress, round, &stop, Some(&stop), true, true);
            return (Ok(stop), total_usage);
        }
        if maybe_compact_subagent(client, &mut messages, &mut total_usage).await {
            emit_sub_progress(
                progress,
                round,
                "auto-compact konteks…",
                Some(&format!("r{round} ↻ auto-compact konteks")),
                false,
                false,
            );
        }
        emit_sub_progress(progress, round, "berpikir…", None, false, false);

        let (mut msg, usage) = match subagent_chat(client, &messages, &tools, progress, round).await {
            Ok(pair) => pair,
            Err(e) => {
                let err_msg = format!("ERROR: subagent [{}] failed: {e}", role.as_str());
                let st = format!("gagal: {e}");
                emit_sub_progress(progress, round, &st, Some(&format!("r{round} ✗ {st}")), true, true);
                return (Ok(err_msg), total_usage);
            }
        };
        add_usage(&mut total_usage, usage);

        let calls = normalize_subagent_calls(
            msg.tool_calls.take().unwrap_or_default(),
            "sub",
            round,
        );
        if calls.is_empty() {
            let done_msg = format!("selesai ({round} ronde)");
            let report_preview = msg
                .content
                .as_deref()
                .map(|c| c.trim().chars().take(120).collect::<String>())
                .filter(|s| !s.is_empty())
                .unwrap_or_default();
            let detail = if report_preview.is_empty() {
                format!("r{round} ✓ {done_msg}")
            } else {
                format!("r{round} ✓ {done_msg}: {report_preview}")
            };
            emit_sub_progress(progress, round, &done_msg, Some(&detail), true, false);
            return (Ok(format_subagent_done(role, round, msg.content)), total_usage);
        }

        let brief = summarize_calls_brief(&calls);
        emit_sub_progress(progress, round, &format!("⚙ {brief}"), None, false, false);

        let call_summaries: Vec<String> = calls
            .iter()
            .map(|c| {
                let p = parse_tool_arguments(&c.function.arguments);
                summarize_tool_args(&c.function.name, &p)
            })
            .collect();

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
        for ((call, res), sum) in calls.into_iter().zip(results).zip(call_summaries) {
            let out = res.unwrap_or_else(|e| format!("ERROR: {e}"));
            let is_err = is_tool_error_output(&out);
            if !is_err {
                all_err = false;
            }
            let icon = if is_err { "✗" } else { "✓" };
            let prev = brief_tool_preview(&out);
            let sum_clip: String = sum.chars().take(32).collect();
            let step_log = if sum_clip.is_empty() {
                format!("r{round} {icon} {} → {prev}", call.function.name)
            } else {
                format!("r{round} {icon} {} {sum_clip} → {prev}", call.function.name)
            };
            emit_sub_progress(progress, round, &step_log, Some(&step_log), false, false);
            let clipped: String = out.chars().take(SUBAGENT_MAX_TOOL_CHARS).collect();
            messages.push(ChatMessage::tool(call.id, clipped));
        }

        if update_error_streak(all_err, sig, &mut last_err_sig, &mut err_streak) {
            let msg_stop = format!("dihentikan (error {err_streak}x identik)");
            emit_sub_progress(
                progress,
                round,
                &msg_stop,
                Some(&format!("r{round} ✗ {msg_stop}")),
                true,
                true,
            );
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
    mode: PermissionMode,
    client: &dyn LlmPort,
    project_context: &dyn ProjectContextPort,
    adapters: &ToolAdapters<'_>,
    confirm: ConfirmFn<'_>,
    mut on_before_write: Option<BeforeWriteFn<'_>>,
    mut on_output: Option<OutputFn<'_>>,
    progress: Option<SubagentProgressFn<'_>>,
) -> (Result<String, String>, UsageRecord) {
    let mut total_usage = UsageRecord::default();
    let (role, mut messages) =
        match init_subagent(args, "worker", cwd, project_context, adapters.skills) {
            Ok(v) => v,
            Err(e) => {
                emit_sub_progress(progress, 0, &e, Some(&e), true, true);
                return (Ok(e), total_usage);
            }
        };
    if role.is_read_only() {
        return run_readonly_subagent(args, cwd, client, project_context, adapters, mode, progress)
            .await;
    }

    emit_sub_progress(progress, 0, "memulai…", Some("▶ worker subagent dimulai"), false, false);
    let tools = subagent_tool_defs(false, adapters.mcp);
    let mut last_err_sig = String::new();
    let mut err_streak = 0usize;
    let mut round = 0usize;

    loop {
        round += 1;
        if round > SUBAGENT_MAX_ROUNDS {
            let stop = format!(
                "Subagent [{}] berhenti: cap {SUBAGENT_MAX_ROUNDS} ronde tercapai tanpa penyelesaian tugas.",
                role.as_str()
            );
            emit_sub_progress(progress, round, &stop, Some(&stop), true, true);
            return (Ok(stop), total_usage);
        }
        if maybe_compact_subagent(client, &mut messages, &mut total_usage).await {
            emit_sub_progress(
                progress,
                round,
                "auto-compact konteks…",
                Some(&format!("r{round} ↻ auto-compact konteks")),
                false,
                false,
            );
        }

        emit_sub_progress(progress, round, "berpikir…", None, false, false);
        if let Some(cb) = on_output.as_mut() {
            cb(format!("▸ [subagent:{} ronde {round}] berpikir…\n", role.as_str()));
        }

        let (mut msg, usage) = match subagent_chat(client, &messages, &tools, progress, round).await {
            Ok(pair) => pair,
            Err(e) => {
                let st = format!("gagal: {e}");
                emit_sub_progress(progress, round, &st, Some(&format!("r{round} ✗ {st}")), true, true);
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
            let done_msg = format!("selesai ({round} ronde)");
            emit_sub_progress(progress, round, &done_msg, Some(&format!("r{round} ✓ {done_msg}")), true, false);
            return (Ok(format_subagent_done(role, round, msg.content)), total_usage);
        }

        msg.tool_calls = Some(calls.clone());
        messages.push(msg);

        let sig = build_round_sig(&calls);
        let mut all_err = true;

        for call in calls {
            let parsed = parse_tool_arguments(&call.function.arguments);
            let sum = summarize_tool_args(&call.function.name, &parsed);
            let short_sum: String = sum.chars().take(40).collect();
            let status_txt = if short_sum.is_empty() {
                format!("⚙ {}", call.function.name)
            } else {
                format!("⚙ {} {short_sum}", call.function.name)
            };
            emit_sub_progress(
                progress,
                round,
                &status_txt,
                Some(&format!("r{round} {status_txt}")),
                false,
                false,
            );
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
                mode,
                adapters,
                confirm,
                bw,
                out_cb,
            )
            .await;

            let out = res.unwrap_or_else(|e| format!("ERROR: {e}"));
            let is_err = is_tool_error_output(&out);
            if !is_err {
                all_err = false;
            }
            let icon = if is_err { "✗" } else { "✓" };
            let prev = brief_tool_preview(&out);
            emit_sub_progress(
                progress,
                round,
                &format!("{icon} {} → {prev}", call.function.name),
                Some(&format!("r{round} {icon} {} → {prev}", call.function.name)),
                false,
                false,
            );
            let clipped: String = out.chars().take(SUBAGENT_MAX_TOOL_CHARS).collect();
            messages.push(ChatMessage::tool(call.id, clipped));
        }

        if update_error_streak(all_err, sig, &mut last_err_sig, &mut err_streak) {
            let st = format!("dihentikan (error {err_streak}x identik)");
            emit_sub_progress(
                progress,
                round,
                &st,
                Some(&format!("r{round} ✗ {st}")),
                true,
                true,
            );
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
