//! Infrastructure Config Store — persistensi preferensi (`config.json`),
//! aturan izin granular (`permissions.json`), dan riwayat prompt (`history.txt`).

use crate::domain::policy::security::PermissionRules;
use crate::domain::ports::{ConfigStorePort, UserPreferences};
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
        cwd.join(".agentcli").join("permissions.json")
    }

    fn history_path() -> PathBuf {
        config_dir().join("history.txt")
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
                if fs::write(&path, json).is_ok() {
                    #[cfg(unix)]
                    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
                }
            }
        }
    }

    fn load_permissions(&self, cwd: &Path) -> PermissionRules {
        let mut merged = Self::read_perms_file(&Self::global_perms_path());
        let project = Self::read_perms_file(&Self::project_perms_path(cwd));
        merged.allow.extend(project.allow);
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

    fn reset_all(&self) -> Result<()> {
        let dir = config_dir();
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        Ok(())
    }
}

