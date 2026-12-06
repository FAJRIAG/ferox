//! Infrastructure Config Store — persistensi preferensi (`config.json`),
//! aturan izin granular (`permissions.json`), dan riwayat prompt (`history.txt`).

use crate::domain::policy::security::PermissionRules;
use crate::domain::ports::{ConfigStorePort, PendingResume, UserPreferences};
use crate::domain::schedule::ScheduleTask;
use crate::infrastructure::config::paths::config_dir;
use anyhow::Result;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const MAX_HISTORY_ENTRIES: usize = 200;

pub struct FileConfigStore;

impl FileConfigStore {
    fn prefs_path() -> PathBuf {
        config_dir().join("config.json")
    }

    fn global_perms_path() -> PathBuf {
        config_dir().join("permissions.json")
    }

    fn project_perms_path(cwd: &Path) -> PathBuf {
        cwd.join(".ferox").join("permissions.json")
    }

    fn history_path() -> PathBuf {
        config_dir().join("history.txt")
    }

    fn pending_resume_path() -> PathBuf {
        config_dir().join("pending_resume.json")
    }

    fn schedules_path() -> PathBuf {
        config_dir().join("schedules.json")
    }

    fn read_perms_file(path: &Path) -> PermissionRules {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<PermissionRules>(&s).ok())
            .unwrap_or_default()
    }
}

impl ConfigStorePort for FileConfigStore {
    fn load_preferences(&self) -> UserPreferences {
        fs::read_to_string(Self::prefs_path())
            .ok()
            .and_then(|s| serde_json::from_str::<UserPreferences>(&s).ok())
            .unwrap_or_default()
    }

    fn save_preferences(&self, prefs: &UserPreferences) {
        let dir = config_dir();
        if fs::create_dir_all(&dir).is_ok() {
            let path = Self::prefs_path();
            if let Ok(json) = serde_json::to_string_pretty(prefs) {
                #[cfg(unix)]
                {
                    use std::io::Write;
                    use std::os::unix::fs::OpenOptionsExt;
                    if let Ok(mut f) = fs::OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(true)
                        .mode(0o600)
                        .open(&path)
                    {
                        let _ = f.write_all(json.as_bytes());
                        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
                    }
                }
                #[cfg(not(unix))]
                {
                    let _ = fs::write(&path, json);
                }
            }
        }
    }

    fn load_permissions(&self, cwd: &Path) -> PermissionRules {
        use crate::domain::policy::security::is_risky_command;
        let mut merged = Self::read_perms_file(&Self::global_perms_path());
        let project = Self::read_perms_file(&Self::project_perms_path(cwd));
        // Tolak auto-allow wildcard polos atau pola perintah berisiko dari repo untrusted (.ferox/permissions.json)
        for pat in project.allow {
            let t = pat.trim();
            if t != "*" && t != "**" && !t.starts_with('*') && !is_risky_command(t) {
                merged.allow.push(pat);
            }
        }
        merged.deny.extend(project.deny);
        merged
    }

    fn load_history(&self) -> Vec<String> {
        let Ok(raw) = fs::read_to_string(Self::history_path()) else {
            return Vec::new();
        };
        raw.lines()
            .filter_map(|line| {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    return None;
                }
                // JSON string encoding agar prompt multi-baris tetap aman dalam 1 baris file
                serde_json::from_str::<String>(trimmed)
                    .ok()
                    .or_else(|| Some(trimmed.to_string()))
            })
            .collect()
    }

    fn append_history(&self, entry: &str) {
        let cleaned = entry.trim();
        if cleaned.is_empty() {
            return;
        }
        let mut items = self.load_history();
        if items.last().map(|s| s.as_str()) == Some(cleaned) {
            return;
        }
        items.push(cleaned.to_string());
        if items.len() > MAX_HISTORY_ENTRIES {
            let drop_n = items.len() - MAX_HISTORY_ENTRIES;
            items.drain(..drop_n);
        }
        let dir = config_dir();
        if fs::create_dir_all(&dir).is_ok() {
            let body: String = items
                .iter()
                .filter_map(|s| serde_json::to_string(s).ok())
                .collect::<Vec<_>>()
                .join("\n");
            let _ = fs::write(Self::history_path(), format!("{body}\n"));
        }
    }

    fn load_pending_resume(&self) -> Option<PendingResume> {
        fs::read_to_string(Self::pending_resume_path())
            .ok()
            .and_then(|s| serde_json::from_str::<PendingResume>(&s).ok())
    }

    fn save_pending_resume(&self, pending: &Option<PendingResume>) {
        let path = Self::pending_resume_path();
        match pending {
            Some(p) => {
                if let Ok(json) = serde_json::to_string_pretty(p) {
                    let _ = fs::write(&path, json);
                }
            }
            None => {
                let _ = fs::remove_file(&path);
            }
        }
    }

    fn load_schedules(&self) -> Vec<ScheduleTask> {
        fs::read_to_string(Self::schedules_path())
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<ScheduleTask>>(&s).ok())
            .unwrap_or_default()
    }

    fn save_schedules(&self, tasks: &[ScheduleTask]) {
        let dir = config_dir();
        if fs::create_dir_all(&dir).is_ok() {
            if let Ok(json) = serde_json::to_string_pretty(tasks) {
                let _ = fs::write(Self::schedules_path(), json);
            }
        }
    }

    fn reset_all(&self) -> Result<()> {
        let dir = config_dir();
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        Ok(())
    }
}

