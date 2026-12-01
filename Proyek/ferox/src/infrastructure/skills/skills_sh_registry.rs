//! Infrastructure Skills Registry — klien native Rust untuk `https://skills.sh/`.
//!
//! Mendukung:
//!   - Pencarian live via `GET https://skills.sh/api/search?q=...&limit=...`
//!   - Instalasi skill langsung dari GitHub (`owner/repo`, `owner/repo/skill`, `owner/repo@skill`,
//!     atau URL `https://skills.sh/...` / `https://github.com/...`) ke `.agents/skills/` (proyek)
//!     atau `~/.agents/skills/` (global) tanpa dependensi Node.js/`npx`.
//!   - Penghapusan skill terpasang secara aman (anti path-traversal).

use crate::domain::ports::{RemoteSkillEntry, SkillInstallOutcome, SkillRegistryPort};
use crate::domain::skill::parse_frontmatter;
use crate::infrastructure::config::paths::{config_dir, config_home};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use rand::Rng;
use reqwest::Client;
use serde_json::Value;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;
use walkdir::WalkDir;

const DEFAULT_SKILLS_API: &str = "https://skills.sh/api/search";

pub struct SkillsShRegistry {
    http: Client,
}

impl SkillsShRegistry {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(format!("ferox/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http }
    }

    fn search_endpoint() -> String {
        env::var("FEROX_SKILLS_API")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_SKILLS_API.to_string())
    }
}

impl Default for SkillsShRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Parsing spesifikasi sumber skill (`owner/repo`, `owner/repo/skill`, `owner/repo@skill`,
/// `https://skills.sh/owner/repo/skill`, `https://github.com/owner/repo`, atau path lokal `file://...`).
pub fn parse_skill_spec(raw: &str) -> Result<(String, Option<String>)> {
    let s = raw.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err(anyhow!("spesifikasi skill kosong — contoh: vercel-labs/agent-skills"));
    }

    // Dukung path/URL repo git lokal atau HTTP langsung untuk pengujian & mirror privat
    if let Some(local_url) = s.strip_prefix("git+file://") {
        return Ok((format!("file://{local_url}"), None));
    }

    let stripped = s
        .strip_prefix("https://www.skills.sh/")
        .or_else(|| s.strip_prefix("https://skills.sh/"))
        .or_else(|| s.strip_prefix("https://github.com/"))
        .or_else(|| s.strip_prefix("http://github.com/"))
        .unwrap_or(s);

    // Format `owner/repo@skill-name`
    if let Some((repo_part, skill_part)) = stripped.split_once('@') {
        let (owner, repo) = validate_owner_repo(repo_part)?;
        let skill = validate_skill_segment(skill_part)?;
        return Ok((format!("https://github.com/{owner}/{repo}.git"), Some(skill)));
    }

    let parts: Vec<&str> = stripped.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return Err(anyhow!(
            "format tidak valid \"{raw}\" — gunakan `owner/repo` atau `owner/repo/nama-skill`"
        ));
    }
    let owner = validate_repo_segment(parts[0])?;
    let repo = validate_repo_segment(parts[1].trim_end_matches(".git"))?;
    let skill_filter = if parts.len() >= 3 {
        Some(validate_skill_segment(parts.last().copied().unwrap_or(""))?)
    } else {
        None
    };

    Ok((
        format!("https://github.com/{owner}/{repo}.git"),
        skill_filter,
    ))
}

fn validate_owner_repo(s: &str) -> Result<(String, String)> {
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() != 2 {
        return Err(anyhow!("format repo harus `owner/repo`, bukan \"{s}\""));
    }
    Ok((
        validate_repo_segment(parts[0])?,
        validate_repo_segment(parts[1].trim_end_matches(".git"))?,
    ))
}

fn validate_repo_segment(seg: &str) -> Result<String> {
    if seg.is_empty()
        || seg == "."
        || seg == ".."
        || !seg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(anyhow!("nama segmen repo tidak valid: \"{seg}\""));
    }
    Ok(seg.to_string())
}

fn validate_skill_segment(seg: &str) -> Result<String> {
    let clean = seg.trim();
    if clean.is_empty()
        || clean == "."
        || clean == ".."
        || clean.contains('/')
        || clean.contains('\\')
        || clean.contains("..")
    {
        return Err(anyhow!("nama skill tidak valid: \"{seg}\""));
    }
    Ok(clean.to_string())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let target = dst.join(&name);
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[async_trait]
impl SkillRegistryPort for SkillsShRegistry {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<RemoteSkillEntry>> {
        let q = query.trim();
        let lim = limit.clamp(1, 50);
        let base = Self::search_endpoint();
        let res = self
            .http
            .get(&base)
            .query(&[("q", q), ("limit", &lim.to_string())])
            .send()
            .await?;

        if !res.status().is_success() {
            return Err(anyhow!(
                "skills.sh search gagal (HTTP {})",
                res.status().as_u16()
            ));
        }

        let data: Value = res.json().await?;
        let arr = data
            .get("skills")
            .and_then(|v| v.as_array())
            .or_else(|| data.as_array())
            .ok_or_else(|| anyhow!("format respons skills.sh tidak dikenali"))?;

        let mut out = Vec::new();
        for item in arr {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let source = item
                .get("source")
                .or_else(|| item.get("repo"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let skill_id = item
                .get("skillId")
                .or_else(|| item.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(&skill_id)
                .to_string();
            let installs = item
                .get("installs")
                .or_else(|| item.get("installCount"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if !name.is_empty() && !source.is_empty() {
                let effective_id = if id.is_empty() {
                    format!("{source}/{skill_id}")
                } else {
                    id
                };
                out.push(RemoteSkillEntry {
                    id: effective_id,
                    source,
                    skill_id,
                    name,
                    installs,
                });
            }
        }
        Ok(out)
    }

    async fn install(&self, spec: &str, cwd: &Path, global: bool) -> Result<SkillInstallOutcome> {
        let (clone_url, skill_filter) = parse_skill_spec(spec)?;

        let suffix: u32 = rand::thread_rng().gen();
        let tmp_dir = env::temp_dir().join(format!("ferox-skill-install-{suffix:x}"));
        let _ = fs::remove_dir_all(&tmp_dir);
        struct TempCleanup(PathBuf);
        impl Drop for TempCleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _tmp_guard = TempCleanup(tmp_dir.clone());

        let clone_out = tokio::time::timeout(
            Duration::from_secs(45),
            Command::new("git")
                .env("GIT_TERMINAL_PROMPT", "0")
                .args(["clone", "--depth", "1", "--quiet", &clone_url])
                .arg(&tmp_dir)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| anyhow!("git clone timeout (>45s) untuk {clone_url}"))??;

        if !clone_out.status.success() {
            let err = String::from_utf8_lossy(&clone_out.stderr);
            return Err(anyhow!(
                "gagal mengambil repo {clone_url}: {}",
                err.trim()
            ));
        }

        // Temukan seluruh folder yang berisi `SKILL.md` di dalam repo
        let mut found: Vec<(String, PathBuf)> = Vec::new();
        for entry in WalkDir::new(&tmp_dir)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.file_name() != ".git")
            .flatten()
        {
            if entry.file_type().is_file() && entry.file_name() == "SKILL.md" {
                if let Some(dir) = entry.path().parent() {
                    let folder_name = if dir == tmp_dir {
                        clone_url
                            .trim_end_matches('/')
                            .trim_end_matches(".git")
                            .rsplit('/')
                            .next()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("skill")
                            .to_string()
                    } else {
                        dir.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    };
                    let raw = fs::read_to_string(entry.path()).unwrap_or_default();
                    let (meta, _) = parse_frontmatter(&raw);
                    let meta_name = meta
                        .get("name")
                        .cloned()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| folder_name.clone());

                    let matched = match &skill_filter {
                        None => true,
                        Some(want) => {
                            let w = want.to_lowercase();
                            meta_name.to_lowercase() == w || folder_name.to_lowercase() == w
                        }
                    };
                    if matched && !meta_name.is_empty() && validate_skill_segment(&meta_name).is_ok() {
                        found.push((meta_name, dir.to_path_buf()));
                    }
                }
            }
        }

        if found.is_empty() {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(anyhow!(
                "tidak ditemukan SKILL.md yang cocok di \"{spec}\""
            ));
        }

        let target_base = if global {
            config_home().join(".agents").join("skills")
        } else {
            cwd.join(".agents").join("skills")
        };
        fs::create_dir_all(&target_base)?;

        let mut installed = Vec::new();
        for (skill_name, src_dir) in found {
            let dst = target_base.join(&skill_name);
            if dst.exists() {
                let _ = fs::remove_dir_all(&dst);
            }
            copy_dir_recursive(&src_dir, &dst)?;
            installed.push(skill_name);
        }

        let _ = fs::remove_dir_all(&tmp_dir);
        installed.sort();
        installed.dedup();
        Ok(SkillInstallOutcome {
            installed,
            target_dir: target_base.to_string_lossy().into_owned(),
        })
    }

    fn remove(&self, name: &str, cwd: &Path, global: bool) -> Result<bool> {
        let safe = validate_skill_segment(name)?;
        let candidates = if global {
            vec![
                config_home().join(".agents").join("skills").join(&safe),
                config_dir().join("skills").join(&safe),
            ]
        } else {
            vec![
                cwd.join(".agents").join("skills").join(&safe),
                cwd.join(".ferox").join("skills").join(&safe),
                cwd.join("skills").join(&safe),
            ]
        };

        let mut removed = false;
        for dir in candidates {
            if dir.is_dir() {
                fs::remove_dir_all(&dir)?;
                removed = true;
            }
        }
        Ok(removed)
    }
}
