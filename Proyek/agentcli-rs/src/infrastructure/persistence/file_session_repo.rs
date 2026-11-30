//! Infrastructure Persistence — repositori sesi berbasis file JSON (`~/.config/agentcli/sessions`).
//!
//! Format JSON 100% kompatibel dengan versi Node.js.

use crate::domain::conversation::session::{
    summarize_session, validate_session_id, SessionRecord, SessionSummary,
};
use crate::domain::ports::SessionRepoPort;
use crate::infrastructure::config::paths::sessions_dir;
use anyhow::{anyhow, Result};
use std::fs;
use std::path::PathBuf;

const MAX_SESSIONS: usize = 50;

pub struct FileSessionRepo;

impl FileSessionRepo {
    fn prune() {
        let dir = sessions_dir();
        let Ok(rd) = fs::read_dir(&dir) else { return };
        let mut items: Vec<(PathBuf, i64)> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) != Some("json") {
                    return None;
                }
                let updated = fs::read_to_string(&p)
                    .ok()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .and_then(|v| v.get("updatedAt").and_then(|x| x.as_i64()))
                    .unwrap_or(0);
                Some((p, updated))
            })
            .collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.1));
        for (old, _) in items.into_iter().skip(MAX_SESSIONS) {
            let _ = fs::remove_file(old);
        }
    }

    fn read_by_id(id: &str) -> Option<SessionRecord> {
        let safe_id = validate_session_id(id).ok()?;
        let text = fs::read_to_string(sessions_dir().join(format!("{safe_id}.json"))).ok()?;
        serde_json::from_str(&text).ok()
    }
}

impl SessionRepoPort for FileSessionRepo {
    fn save(&self, record: &SessionRecord) -> Result<String> {
        let safe_id = validate_session_id(&record.id).map_err(|e| anyhow!(e))?;
        let dir = sessions_dir();
        fs::create_dir_all(&dir)?;
        let mut to_save = record.clone();
        to_save.id = safe_id.clone();
        let json = serde_json::to_string(&to_save)?;
        fs::write(dir.join(format!("{safe_id}.json")), json)?;
        Self::prune();
        Ok(safe_id)
    }

    fn list(&self, cwd: Option<&str>, limit: usize) -> Vec<SessionSummary> {
        let dir = sessions_dir();
        let Ok(rd) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let Ok(rec) = serde_json::from_str::<SessionRecord>(&text) else {
                continue;
            };
            if let Some(filter_cwd) = cwd {
                if rec.cwd != filter_cwd {
                    continue;
                }
            }
            out.push(summarize_session(&rec));
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        out.truncate(limit);
        out
    }

    fn load(&self, reference: &str) -> Option<SessionRecord> {
        let mut key = reference.trim();
        if key.is_empty() {
            return None;
        }
        if key == "latest" || key == "last" {
            key = "1";
        }
        let all = self.list(None, MAX_SESSIONS);
        if let Ok(n) = key.parse::<usize>() {
            if n.to_string() == key && n >= 1 && n <= all.len() {
                return Self::read_by_id(&all[n - 1].id);
            }
        }
        if let Some(exact) = all.iter().find(|s| s.id == key) {
            return Self::read_by_id(&exact.id);
        }
        let prefixed: Vec<&SessionSummary> = all.iter().filter(|s| s.id.starts_with(key)).collect();
        if prefixed.len() == 1 {
            Self::read_by_id(&prefixed[0].id)
        } else {
            None
        }
    }
}
