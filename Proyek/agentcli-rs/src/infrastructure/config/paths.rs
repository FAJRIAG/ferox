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
