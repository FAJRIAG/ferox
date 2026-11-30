//! Infrastructure Project Context — memuat AGENTS.md / CLAUDE.md / GEMINI.md dari cwd.

use crate::domain::ports::ProjectContextPort;
use std::fs;
use std::path::Path;

const MAX_CONTEXT_BYTES: usize = 12 * 1024;
const CONTEXT_FILES: &[&str] = &["AGENTS.md", "CLAUDE.md", "GEMINI.md"];

pub struct FileProjectContext;

impl ProjectContextPort for FileProjectContext {
    fn load_context(&self, cwd: &Path) -> String {
        for name in CONTEXT_FILES {
            let p = cwd.join(name);
            let Ok(meta) = fs::metadata(&p) else {
                continue;
            };
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            if (meta.len() as usize) > MAX_CONTEXT_BYTES {
                let clipped: String = text.chars().take(MAX_CONTEXT_BYTES).collect();
                return format!("{clipped}\n[... truncated]");
            }
            return text;
        }
        String::new()
    }
}
