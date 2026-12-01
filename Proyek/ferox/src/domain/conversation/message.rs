//! Domain Conversation — pesan protokol OpenAI & aturan murni riwayat percakapan.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolFunction {
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "default_tool_type")]
    pub call_type: String,
    pub function: ToolFunction,
}

fn default_tool_type() -> String {
    "function".to_string()
}

/// Pesan percakapan protokol OpenAI (kompatibel 100% dengan JSON sesi versi Node.js).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatMessage {
    pub role: String,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn assistant(content: Option<String>, tool_calls: Option<Vec<ToolCall>>) -> Self {
        Self {
            role: "assistant".to_string(),
            content,
            tool_calls,
            tool_call_id: None,
        }
    }

    pub fn tool(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_string(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

/// Blok render UI yang dihasilkan dari riwayat percakapan.
#[derive(Debug, Clone, PartialEq)]
pub enum RenderBlock {
    User {
        text: String,
    },
    Assistant {
        text: String,
    },
    Tool {
        name: String,
        summary: String,
        result: String,
        error: bool,
        duration_ms: Option<u64>,
    },
}

/// Jaga validitas protokol OpenAI pasca error di tengah giliran:
/// buang seluruh ekor turn yang menggantung (user + assistant tool_calls parsial + tool).
pub fn rollback_failed_turn(messages: &mut Vec<ChatMessage>) {
    let min_keep = usize::from(messages.first().is_some_and(|m| m.role == "system"));
    while messages.len() > min_keep && messages.last().map(|m| m.role.as_str()) != Some("user") {
        messages.pop();
    }
    if messages.len() > min_keep && messages.last().map(|m| m.role.as_str()) == Some("user") {
        messages.pop();
    }
}

/// Kembalikan riwayat pesan ke panjang tepat sebelum turn gagal/dibatalkan dimulai
/// (membuang seluruh steered messages maupun partial tool calls dalam turn itu).
pub fn rollback_turn_to(messages: &mut Vec<ChatMessage>, base_len: usize) {
    let target = base_len.min(messages.len());
    messages.truncate(target);
}

/// Parse string JSON arguments dari tool call secara defensif.
pub fn parse_tool_arguments(raw: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(v) if v.is_object() => v,
        _ => Value::Object(serde_json::Map::new()),
    }
}

/// Deteksi seragam apakah output tool menandakan kegagalan (`ERROR:`, `BLOCKED`, `unknown tool:`, atau `exit != 0`).
pub fn is_tool_error_output(text: &str) -> bool {
    let t = text.trim_start();
    if t.starts_with("ERROR:")
        || t.starts_with("BLOCKED ")
        || t.starts_with("SANDBOX BLOCKED:")
        || t.starts_with("unknown tool:")
    {
        return true;
    }
    if let Some(rest) = t.strip_prefix("exit ") {
        if rest.starts_with('?') {
            return true;
        }
        let code = rest
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap_or("");
        if !code.is_empty() && code != "0" {
            return true;
        }
    }
    false
}

/// Ringkas argumen utama sebuah tool call untuk log/UI.
pub fn summarize_tool_args(name: &str, args: &Value) -> String {
    let pick = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    match name {
        "run_bash" => pick("command").split_whitespace().collect::<Vec<_>>().join(" "),
        "write_file" | "edit_file" => pick("path"),
        "skill" => pick("name"),
        "subagent" => {
            let role = args
                .get("role")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("worker");
            let task: String = pick("task").chars().take(72).collect();
            format!("[{role}] {task}")
        }
        "web_fetch" => pick("url"),
        "web_search" => pick("query"),
        _ => {
            let p = pick("path");
            if !p.is_empty() {
                p
            } else {
                pick("pattern")
            }
        }
    }
}

/// Hitung jumlah giliran user dalam percakapan.
pub fn count_user_turns(messages: &[ChatMessage]) -> usize {
    messages.iter().filter(|m| m.role == "user").count()
}

/// Konversi array `ChatMessage` menjadi blok render UI (untuk `/resume`, `/compact`, `/undo`).
pub fn messages_to_blocks(messages: &[ChatMessage]) -> Vec<RenderBlock> {
    let mut blocks = Vec::new();
    let mut call_by_id: HashMap<String, (String, Value)> = HashMap::new();

    for m in messages {
        match m.role.as_str() {
            "user" => {
                if let Some(text) = m.content.as_deref().filter(|s| !s.is_empty()) {
                    blocks.push(RenderBlock::User {
                        text: text.to_string(),
                    });
                }
            }
            "assistant" => {
                if let Some(text) = m.content.as_deref().filter(|s| !s.is_empty()) {
                    blocks.push(RenderBlock::Assistant {
                        text: text.to_string(),
                    });
                }
                if let Some(calls) = &m.tool_calls {
                    for tc in calls {
                        let args = parse_tool_arguments(&tc.function.arguments);
                        call_by_id.insert(tc.id.clone(), (tc.function.name.clone(), args));
                    }
                }
            }
            "tool" => {
                let (name, args) = m
                    .tool_call_id
                    .as_deref()
                    .and_then(|id| call_by_id.get(id).cloned())
                    .unwrap_or_else(|| ("tool".to_string(), Value::Object(Default::default())));
                let text = m.content.clone().unwrap_or_default();
                let summary = summarize_tool_args(&name, &args);
                let error = is_tool_error_output(&text);
                blocks.push(RenderBlock::Tool {
                    name,
                    summary,
                    result: text,
                    error,
                    duration_ms: None,
                });
            }
            _ => {}
        }
    }
    blocks
}
