//! Infrastructure Config — lokasi direktori konfigurasi & state lokal `~/.config/ferox`.
//!
//! Mendukung override direktori home lewat environment variable `FEROX_HOME`.

use std::env;
use std::path::PathBuf;

pub fn config_home() -> PathBuf {
    if let Ok(custom) = env::var("FEROX_HOME") {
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
    config_home().join(".config").join("ferox")
}

pub fn sessions_dir() -> PathBuf {
    config_dir().join("sessions")
}

pub fn checkpoints_dir() -> PathBuf {
    config_dir().join("checkpoints")
}

/// Direktori worktree git per sesi (`thread per worktree`).
pub fn worktrees_dir() -> PathBuf {
    config_dir().join("worktrees")
}
