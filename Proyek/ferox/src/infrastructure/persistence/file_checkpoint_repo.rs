//! Infrastructure Persistence — snapshot checkpoint file per sesi (`~/.config/ferox/checkpoints`).
//!
//! Format JSON 100% kompatibel dengan versi Node.js.

use crate::domain::conversation::message::ChatMessage;
use crate::domain::conversation::session::validate_session_id;
use crate::domain::ports::{CheckpointPort, CheckpointSummary, UndoOutcome};
use crate::infrastructure::config::paths::checkpoints_dir;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_CHECKPOINTS: usize = 30;
const MAX_SNAPSHOT_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FileSnapshot {
    existed: bool,
    #[serde(default)]
    skipped: bool,
    content: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckpointEntry {
    id: i64,
    created_at: i64,
    label: String,
    convo_length: usize,
    files: BTreeMap<String, FileSnapshot>,
}

pub struct FileCheckpointStore {
    session_id: String,
    dir_override: Option<PathBuf>,
    items: Vec<CheckpointEntry>,
    draft: Option<CheckpointEntry>,
}

impl FileCheckpointStore {
    pub fn new(session_id: &str) -> Self {
        Self::new_inner(session_id, None)
    }

    pub fn with_dir(session_id: &str, dir: PathBuf) -> Self {
        Self::new_inner(session_id, Some(dir))
    }

    fn new_inner(session_id: &str, dir_override: Option<PathBuf>) -> Self {
        let mut s = Self {
            session_id: String::new(),
            dir_override,
            items: Vec::new(),
            draft: None,
        };
        s.reset(session_id);
        s
    }

    fn base_dir(&self) -> PathBuf {
        self.dir_override.clone().unwrap_or_else(checkpoints_dir)
    }

    fn file_path(&self) -> PathBuf {
        self.base_dir().join(format!("{}.json", self.session_id))
    }

    fn load_disk(&self) -> Vec<CheckpointEntry> {
        fs::read_to_string(self.file_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save_disk(&self) {
        let dir = self.base_dir();
        if fs::create_dir_all(&dir).is_ok() {
            if let Ok(json) = serde_json::to_string(&self.items) {
                let _ = fs::write(self.file_path(), json);
            }
        }
    }
}

fn normalize_lexical_path(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
    }
    if out.as_os_str().is_empty() {
        p.to_path_buf()
    } else {
        out
    }
}

impl CheckpointPort for FileCheckpointStore {
    fn reset(&mut self, session_id: &str) {
        self.session_id = validate_session_id(session_id).unwrap_or_else(|_| "default".to_string());
        self.draft = None;
        self.items = self.load_disk();
    }

    fn begin_turn(&mut self, label: &str, convo_len: usize) {
        let now = Utc::now().timestamp_millis();
        let clean_label: String = label
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(60)
            .collect();
        self.draft = Some(CheckpointEntry {
            id: now,
            created_at: now,
            label: clean_label,
            convo_length: convo_len,
            files: BTreeMap::new(),
        });
    }

    fn capture_file(&mut self, abs_path: &Path) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let norm = fs::canonicalize(abs_path).unwrap_or_else(|_| normalize_lexical_path(abs_path));
        let key = norm.to_string_lossy().into_owned();
        if draft.files.contains_key(&key) {
            return;
        }
        match fs::metadata(abs_path) {
            Ok(meta) => {
                if meta.len() > MAX_SNAPSHOT_BYTES {
                    draft.files.insert(
                        key,
                        FileSnapshot {
                            existed: true,
                            skipped: true,
                            content: None,
                        },
                    );
                } else {
                    let content = fs::read_to_string(abs_path).ok();
                    draft.files.insert(
                        key,
                        FileSnapshot {
                            existed: true,
                            skipped: content.is_none(),
                            content,
                        },
                    );
                }
            }
            Err(_) => {
                draft.files.insert(
                    key,
                    FileSnapshot {
                        existed: false,
                        skipped: false,
                        content: None,
                    },
                );
            }
        }
    }

    fn commit_turn(&mut self) -> bool {
        let Some(draft) = self.draft.take() else {
            return false;
        };
        if draft.files.is_empty() {
            return false;
        }
        self.items.push(draft);
        if self.items.len() > MAX_CHECKPOINTS {
            let excess = self.items.len() - MAX_CHECKPOINTS;
            self.items.drain(..excess);
        }
        self.save_disk();
        true
    }

    fn undo(&mut self, reference: Option<&str>, messages: &mut Vec<ChatMessage>) -> UndoOutcome {
        if self.items.is_empty() {
            return UndoOutcome {
                ok: false,
                reason: "belum ada checkpoint untuk di-undo".to_string(),
                undone_count: 0,
                label: String::new(),
                restored: vec![],
                deleted: vec![],
                skipped: vec![],
            };
        }

        let target_idx = match reference.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            None => self.items.len() - 1,
            Some(raw) => match raw.parse::<usize>() {
                Ok(n) if n.to_string() == raw && n >= 1 && n <= self.items.len() => n - 1,
                _ => {
                    return UndoOutcome {
                        ok: false,
                        reason: format!(
                            "checkpoint \"{raw}\" tidak valid (tersedia: 1..{})",
                            self.items.len()
                        ),
                        undone_count: 0,
                        label: String::new(),
                        restored: vec![],
                        deleted: vec![],
                        skipped: vec![],
                    };
                }
            },
        };

        let to_undo = self.items[target_idx..].to_vec();
        let mut restored = BTreeSet::new();
        let mut deleted = BTreeSet::new();
        let mut skipped = BTreeSet::new();

        for cp in to_undo.iter().rev() {
            for (file_path, snap) in &cp.files {
                if snap.skipped {
                    restored.remove(file_path);
                    deleted.remove(file_path);
                    skipped.insert(file_path.clone());
                    continue;
                }
                skipped.remove(file_path);
                let p = Path::new(file_path);
                if snap.existed {
                    if let Some(parent) = p.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if let Some(ref content) = snap.content {
                        let _ = fs::write(p, content);
                    }
                    deleted.remove(file_path);
                    restored.insert(file_path.clone());
                } else {
                    if p.exists() {
                        let _ = fs::remove_file(p);
                    }
                    restored.remove(file_path);
                    deleted.insert(file_path.clone());
                }
            }
        }

        let target = &self.items[target_idx];
        let target_label = target.label.clone();
        let convo_len = target.convo_length;
        let undone_count = to_undo.len();

        self.items.truncate(target_idx);
        self.save_disk();

        if convo_len >= 1 && convo_len <= messages.len() {
            messages.truncate(convo_len);
        }

        UndoOutcome {
            ok: true,
            reason: String::new(),
            undone_count,
            label: target_label,
            restored: restored.into_iter().collect(),
            deleted: deleted.into_iter().collect(),
            skipped: skipped.into_iter().collect(),
        }
    }

    fn list_summaries(&self, cwd: &Path) -> Vec<CheckpointSummary> {
        self.items
            .iter()
            .enumerate()
            .map(|(i, cp)| CheckpointSummary {
                index: i + 1,
                label: cp.label.clone(),
                created_at: cp.created_at,
                files: cp.files.keys().map(|f| rel_display(cwd, f)).collect(),
            })
            .collect()
    }

    fn format_list(&self, cwd: &Path) -> String {
        if self.items.is_empty() {
            return "belum ada checkpoint pada sesi ini".to_string();
        }
        self.items
            .iter()
            .enumerate()
            .map(|(i, cp)| {
                let when = DateTime::from_timestamp_millis(cp.created_at)
                    .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_else(|| "?".to_string());
                let files: Vec<String> = cp
                    .files
                    .keys()
                    .map(|f| rel_display(cwd, f))
                    .collect();
                format!(
                    "{:>2}. [{}] \"{}\" ({} file: {})",
                    i + 1,
                    when,
                    cp.label,
                    files.len(),
                    files.join(", ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn format_undo_result(&self, res: &UndoOutcome, cwd: &Path) -> String {
        if !res.ok {
            return res.reason.clone();
        }
        let mut lines = vec![format!(
            "undo berhasil ({} checkpoint dikembalikan — \"{}\")",
            res.undone_count, res.label
        )];
        for f in &res.restored {
            lines.push(format!("  dipulihkan: {}", rel_display(cwd, f)));
        }
        for f in &res.deleted {
            lines.push(format!("  dihapus   : {}", rel_display(cwd, f)));
        }
        for f in &res.skipped {
            lines.push(format!("  dilewati  : {} (>512KB)", rel_display(cwd, f)));
        }
        lines.join("\n")
    }
}

fn rel_display(cwd: &Path, abs: &str) -> String {
    let p = Path::new(abs);
    p.strip_prefix(cwd)
        .ok()
        .map(|r| r.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| abs.to_string())
}
