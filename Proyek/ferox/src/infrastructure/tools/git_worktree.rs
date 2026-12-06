//! Infrastructure Tools — adapter git worktree untuk isolasi thread-per-sesi.
//!
//! Worktree dibuat di `~/.config/ferox/worktrees/<session_id>` dengan branch
//! `ferox/<session_id>` sehingga direktori repo pengguna tetap bersih dan
//! beberapa sesi agent bisa bekerja paralel tanpa saling menimpa.

use crate::domain::ports::{WorktreeInfo, WorktreePort};
use crate::domain::conversation::session::validate_session_id;
use crate::infrastructure::config::paths::worktrees_dir;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub struct GitWorktree;

impl GitWorktree {
    async fn git(cwd: &Path, args: &[&str]) -> Result<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .output()
            .await
            .map_err(|e| anyhow!("gagal menjalankan git: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !out.status.success() {
            let detail = if stderr.is_empty() { stdout } else { stderr };
            return Err(anyhow!("git {}", detail));
        }
        Ok(if stdout.is_empty() { stderr } else { stdout })
    }

    async fn require_repo(cwd: &Path) -> Result<String> {
        Self::git(cwd, &["rev-parse", "--show-toplevel"]).await
    }
}

#[async_trait]
impl WorktreePort for GitWorktree {
    async fn create(&self, session_id: &str, repo_cwd: &Path) -> Result<PathBuf> {
        Self::require_repo(repo_cwd)
            .await
            .map_err(|_| anyhow!("bukan repo git — worktree hanya untuk repo git"))?;
        let safe_id = validate_session_id(session_id).map_err(|e| anyhow!("{e}"))?;
        let path = worktrees_dir().join(&safe_id);
        if path.exists() {
            return Ok(path); // idempotent: worktree sesi ini sudah ada
        }
        let branch = format!("ferox/{safe_id}");
        if Self::git(
            repo_cwd,
            &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
        )
        .await
        .is_ok()
        {
            Self::git(
                repo_cwd,
                &["worktree", "add", &path.to_string_lossy(), &branch],
            )
            .await?;
        } else {
            Self::git(
                repo_cwd,
                &["worktree", "add", "-b", &branch, &path.to_string_lossy()],
            )
            .await?;
        }
        Ok(path)
    }

    async fn list(&self, repo_cwd: &Path) -> Result<Vec<WorktreeInfo>> {
        Self::require_repo(repo_cwd)
            .await
            .map_err(|_| anyhow!("bukan repo git"))?;
        let raw = Self::git(repo_cwd, &["worktree", "list", "--porcelain"]).await?;
        let mut out = Vec::new();
        let mut path = String::new();
        let mut branch = String::new();
        let mut head = String::new();
        let flush = |path: &mut String, branch: &mut String, head: &mut String, out: &mut Vec<WorktreeInfo>| {            if !path.is_empty() {
                out.push(WorktreeInfo {
                    path: std::mem::take(path),
                    branch: std::mem::take(branch),
                    head: std::mem::take(head),
                });
            }
        };
        for line in raw.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                flush(&mut path, &mut branch, &mut head, &mut out);
                path = p.to_string();
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = b.trim_start_matches("refs/heads/").to_string();
            } else if let Some(h) = line.strip_prefix("HEAD ") {
                head = h.chars().take(12).collect();
            }
        }
        flush(&mut path, &mut branch, &mut head, &mut out);
        Ok(out)
    }

    async fn remove(&self, path: &Path) -> Result<String> {
        Self::git(path, &["rev-parse", "--show-toplevel"]).await?;
        let repo = match Self::git(path, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await {
            Ok(p) => PathBuf::from(p.trim())
                .parent()
                .map(|x| x.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(".")),
            Err(_) => PathBuf::from("."),
        };
        // `git worktree remove` harus dijalankan dari repo utama.
        Self::git(&repo, &["worktree", "remove", &path.to_string_lossy()])
            .await
            .map(|_| format!("worktree {} dihapus", path.display()))
    }

    async fn prune(&self, repo_cwd: &Path) -> Result<String> {
        Self::require_repo(repo_cwd).await?;
        Self::git(repo_cwd, &["worktree", "prune", "-v"]).await
    }
}
