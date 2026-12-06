//! Domain Session — identitas sesi, validasi ID anti path-traversal, dan format metadata.

use crate::domain::conversation::message::ChatMessage;
use chrono::{DateTime, Utc};
use rand::Rng;
use serde::{Deserialize, Serialize};

/// Format JSON sesi di disk (`~/.config/ferox/sessions/<id>.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub id: String,
    pub cwd: String,
    pub model: String,
    pub updated_at: i64,
    pub messages: Vec<ChatMessage>,
    /// Antrean pesan yang belum dieksekusi (durable queue — survive restart).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub id: String,
    pub cwd: String,
    pub model: String,
    pub updated_at: i64,
    pub turns: usize,
    pub preview: String,
}

/// Validasi ID sesi agar aman dijadikan nama file (anti path traversal).
pub fn validate_session_id(id: &str) -> Result<String, String> {
    let clean = id.trim();
    let ok = !clean.is_empty()
        && clean != "."
        && clean != ".."
        && clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !ok {
        return Err(format!("Invalid session id: {id}"));
    }
    Ok(clean.to_string())
}

/// Buat ID sesi baru: `YYYYMMDD-HHMMSS-<4-alnum>`.
pub fn create_session_id() -> String {
    let ts = Utc::now().format("%Y%m%d-%H%M%S");
    let mut rng = rand::thread_rng();
    let suffix: String = (0..4)
        .map(|_| {
            const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
            CHARS[rng.gen_range(0..CHARS.len())] as char
        })
        .collect();
    format!("{ts}-{suffix}")
}

/// Ekstrak ringkasan metadata dari `SessionRecord`.
pub fn summarize_session(data: &SessionRecord) -> SessionSummary {
    let preview = data
        .messages
        .iter()
        .find(|m| m.role == "user")
        .and_then(|m| m.content.as_deref())
        .map(|s| {
            let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
            collapsed.chars().take(60).collect::<String>()
        })
        .unwrap_or_default();
    let turns = data.messages.iter().filter(|m| m.role == "user").count();
    SessionSummary {
        id: data.id.clone(),
        cwd: data.cwd.clone(),
        model: data.model.clone(),
        updated_at: data.updated_at,
        turns,
        preview,
    }
}

/// Format daftar sesi untuk REPL & TUI.
pub fn format_sessions(sessions: &[SessionSummary]) -> String {
    if sessions.is_empty() {
        return "belum ada sesi tersimpan".to_string();
    }
    sessions
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let when = DateTime::from_timestamp_millis(s.updated_at)
                .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_else(|| "?".to_string());
            let short_model = s.model.rsplit('/').next().unwrap_or(&s.model);
            let head = format!(
                "{:>2}. {} ({} turn · {} · {})",
                i + 1,
                s.id,
                s.turns,
                short_model,
                when
            );
            if s.preview.is_empty() {
                format!("{head}\n    {}", s.cwd)
            } else {
                format!("{head}\n    \"{}\" — {}", s.preview, s.cwd)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
