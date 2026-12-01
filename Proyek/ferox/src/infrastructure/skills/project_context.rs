//! Infrastructure Project Context — memuat AGENTS.md / CLAUDE.md / GEMINI.md dari cwd.

use crate::domain::ports::ProjectContextPort;
use std::fs;
use std::path::Path;

const MAX_CONTEXT_BYTES: usize = 12 * 1024;
const CONTEXT_FILES: &[&str] = &["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
const LOCAL_RULES_FILE: &str = ".ferox/rules.md";

pub struct FileProjectContext;

impl ProjectContextPort for FileProjectContext {
    fn load_context(&self, cwd: &Path) -> String {
        let mut parts: Vec<String> = Vec::new();
        for name in CONTEXT_FILES {
            let p = cwd.join(name);
            if let Ok(text) = fs::read_to_string(&p) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                    break;
                }
            }
        }
        if let Ok(extra) = fs::read_to_string(cwd.join(LOCAL_RULES_FILE)) {
            let trimmed = extra.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        }
        if parts.is_empty() {
            return String::new();
        }
        let combined = parts.join("\n\n");
        if combined.len() > MAX_CONTEXT_BYTES {
            let cut = combined
                .char_indices()
                .map(|(i, c)| i + c.len_utf8())
                .take_while(|&end| end <= MAX_CONTEXT_BYTES)
                .last()
                .unwrap_or(0);
            format!("{}\n[... truncated]", &combined[..cut])
        } else {
            combined
        }
    }
}
