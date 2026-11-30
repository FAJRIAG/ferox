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

    // Tentukan batas potong:
    //  - Multi-turn normal: simpan `keep_turns` pesan user terakhir utuh.
    //  - Single-turn raksasa (>24 pesan, mis. 60+ ronde tool call): simpan 8 ronde assistant+tool terakhir utuh.
    let mut mid_turn_user_goal: Option<String> = None;
    let split_idx = if user_indices.len() > keep_turns && messages.len() > 4 {
        user_indices[user_indices.len() - keep_turns]
    } else if messages.len() > 24 {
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
        if asst_tool_indices.len() <= 8 {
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
        mid_turn_user_goal = user_indices
            .last()
            .and_then(|&idx| messages[idx].content.clone());
        asst_tool_indices[asst_tool_indices.len() - 8]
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
             Preserve: key goals, decisions, modified file paths, errors found, and pending tasks. \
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
        next.push(ChatMessage::user(format!(
            "[Tugas pengguna & ringkasan progres sejauh ini]\nTugas asli: {goal}\n\nProgres yang sudah selesai:\n{summary}\n\nLanjutkan sisa pekerjaan sampai tuntas dari langkah terakhir di bawah."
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
