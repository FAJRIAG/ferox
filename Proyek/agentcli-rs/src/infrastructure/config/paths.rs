//! Infrastructure Config — lokasi direktori konfigurasi & state lokal `~/.config/agentcli`.
//!
//! 100% kompatibel dengan `AGENTCLI_HOME` versi Node.js.

use std::env;
use std::path::PathBuf;

pub fn config_home() -> PathBuf {
    if let Ok(custom) = env::var("AGENTCLI_HOME") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    env::var("HOME")
        .or_else(|_| env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    config_home().join(".config").join("agentcli")
}

pub fn sessions_dir() -> PathBuf {
    config_dir().join("sessions")
}

pub fn checkpoints_dir() -> PathBuf {
    config_dir().join("checkpoints")
}

/// Lokasi folder `skills/` bawaan di samping binary / Cargo manifest.
pub fn bundled_skills_dir() -> Option<PathBuf> {
    if let Ok(exe) = env::current_exe() {
        let mut dir = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..4 {
            if let Some(d) = dir {
                let candidate = d.join("skills");
                if candidate.is_dir() {
                    return Some(candidate);
                }
                dir = d.parent().map(|p| p.to_path_buf());
            } else {
                break;
            }
        }
    }
    let manifest_skills = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("skills");
    if manifest_skills.is_dir() {
        Some(manifest_skills)
    } else {
        None
    }
}
