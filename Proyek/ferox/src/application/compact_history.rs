//! Application Use Case — pemadatan riwayat percakapan lama (`/compact`).

use crate::domain::conversation::message::ChatMessage;
use crate::domain::conversation::usage::{estimate_messages_tokens, UsageRecord};
use crate::domain::ports::LlmPort;
use anyhow::Result;

#[derive(Debug, Clone)]
pub struct CompactOutcome {
    pub compacted: bool,
    pub reason: String,
    pub before_count: usize,
    pub after_count: usize,
    pub before_tokens: u64,
    pub after_tokens: u64,
    pub usage: Option<UsageRecord>,
}

pub async fn compact_messages(
    client: &dyn LlmPort,
    messages: &mut Vec<ChatMessage>,
    instruction: &str,
    keep_turns: usize,
) -> Result<CompactOutcome> {
    let user_indices: Vec<usize> = messages
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, m)| if m.role == "user" { Some(i) } else { None })
        .collect();

    let in_tool_turn = messages.last().is_some_and(|m| m.role == "tool");
    let asst_tool_indices: Vec<usize> = messages
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, m)| {
            if m.role == "assistant" && m.tool_calls.as_ref().is_some_and(|v| !v.is_empty()) {
                Some(i)
            } else {
                None
            }
        })
        .collect();

    // Tentukan batas potong:
    //  - Multi-turn normal: simpan `keep_turns` pesan user terakhir utuh.
    //  - Tengah giliran tool yang sangat panjang (atau >24 pesan akibat banyak tool calls paralel/beruntun):
    //    potong pada batas `assistant(tool_calls)` agar ronde tool terakhir tetap utuh.
    let keep_turns = keep_turns.max(1);
    let mut mid_turn_user_goal: Option<String> = None;
    let normal_split = if user_indices.len() > keep_turns && messages.len() > 4 {
        Some(user_indices[user_indices.len() - keep_turns])
    } else {
        None
    };

    let split_idx = match normal_split {
        Some(idx)
            if !(in_tool_turn
                && messages.len().saturating_sub(idx) > 24
                && asst_tool_indices.len() >= 2) =>
        {
            idx
        }
        _ if messages.len() > 24 && asst_tool_indices.len() >= 2 => {
            let keep_asst = 8.min(asst_tool_indices.len().saturating_sub(1).max(1));
            let cut = asst_tool_indices[asst_tool_indices.len() - keep_asst];
            let last_user_idx = user_indices.iter().copied().rfind(|&u| u < cut);
            if let Some(u_idx) = last_user_idx {
                mid_turn_user_goal = Some(
                    messages[u_idx]
                        .content
                        .clone()
                        .unwrap_or_else(|| "(lanjutkan tugas aktif)".to_string()),
                );
                cut
            } else if let Some(idx) = normal_split {
                idx
            } else {
                return Ok(CompactOutcome {
                    compacted: false,
                    reason: "riwayat masih pendek, belum perlu dipadatkan".to_string(),
                    before_count: messages.len(),
                    after_count: messages.len(),
                    before_tokens: 0,
                    after_tokens: 0,
                    usage: None,
                });
            }
        }
        _ => {
            return Ok(CompactOutcome {
                compacted: false,
                reason: "riwayat masih pendek, belum perlu dipadatkan".to_string(),
                before_count: messages.len(),
                after_count: messages.len(),
                before_tokens: 0,
                after_tokens: 0,
                usage: None,
            });
        }
    };

    let head = messages[0].clone();
    let old_msgs = &messages[1..split_idx];
    let tail = messages[split_idx..].to_vec();
    if old_msgs.is_empty() {
        return Ok(CompactOutcome {
            compacted: false,
            reason: "tidak ada giliran lama untuk dipadatkan".to_string(),
            before_count: messages.len(),
            after_count: messages.len(),
            before_tokens: 0,
            after_tokens: 0,
            usage: None,
        });
    }

    let transcript = old_msgs
        .iter()
        .map(|m| {
            let content = m.content.as_deref().unwrap_or("");
            if m.role == "tool" {
                let clip: String = content.chars().take(500).collect();
                return format!("[tool]: {clip}");
            }
            let tools = m
                .tool_calls
                .as_ref()
                .filter(|v| !v.is_empty())
                .map(|v| {
                    let names: Vec<&str> = v.iter().map(|t| t.function.name.as_str()).collect();
                    format!(" [calls: {}]", names.join(", "))
                })
                .unwrap_or_default();
            let clip: String = content.chars().take(1500).collect();
            format!("[{}]{}: {}", m.role, tools, clip)
        })
        .collect::<Vec<_>>()
        .join("\n");

    let focus = if instruction.trim().is_empty() {
        String::new()
    } else {
        format!("\nSpecial focus requested by user: {}", instruction.trim())
    };

    let summary_prompt = vec![
        ChatMessage::system(
            "You summarize coding agent conversations concisely so work can continue seamlessly. \
             Preserve strictly: explicit user constraints, negative rules (\"do not\" / \"jangan\"), \
             requested stack/libraries, preferred response language, key goals, decisions, \
             modified file paths, errors found, and pending tasks. \
             Use terse bullet points. Never invent details.",
        ),
        ChatMessage::user(format!(
            "Summarize this earlier conversation:{focus}\n\n{transcript}"
        )),
    ];

    let before_count = messages.len();
    let before_tokens = estimate_messages_tokens(messages);

    let (reply, usage) = client.chat(&summary_prompt, None, false, None).await?;
    let summary = reply.content.unwrap_or_default().trim().to_string();
    if summary.is_empty() {
        return Ok(CompactOutcome {
            compacted: false,
            reason: "model mengembalikan ringkasan kosong".to_string(),
            before_count,
            after_count: before_count,
            before_tokens,
            after_tokens: before_tokens,
            usage: Some(usage),
        });
    }

    let mut next = Vec::with_capacity(3 + tail.len());
    next.push(head);
    if let Some(goal) = mid_turn_user_goal {
        let orig_goal = if let Some(after_hdr) = goal.strip_prefix("[Tugas pengguna & ringkasan progres sejauh ini]\nTugas asli: ") {
            after_hdr
                .split("\n\nProgres yang sudah selesai:")
                .next()
                .unwrap_or(after_hdr)
                .to_string()
        } else {
            goal
        };
        next.push(ChatMessage::user(format!(
            "[Tugas pengguna & ringkasan progres sejauh ini]\nTugas asli: {orig_goal}\n\nProgres yang sudah selesai:\n{summary}\n\nLanjutkan sisa pekerjaan sampai tuntas dari langkah terakhir di bawah."
        )));
    } else {
        next.push(ChatMessage::user(format!(
            "[Ringkasan percakapan sebelumnya]\n{summary}"
        )));
        next.push(ChatMessage::assistant(
            Some("Dipahami. Konteks sebelumnya sudah diringkas, saya lanjutkan.".to_string()),
            None,
        ));
    }
    next.extend(tail);
    *messages = next;

    Ok(CompactOutcome {
        compacted: true,
        reason: String::new(),
        before_count,
        after_count: messages.len(),
        before_tokens,
        after_tokens: estimate_messages_tokens(messages),
        usage: Some(usage),
    })
}
