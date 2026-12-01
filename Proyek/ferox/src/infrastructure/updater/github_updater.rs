//! Infrastructure Updater — pengecekan rilis terbaru GitHub + self-update lintas OS terverifikasi SHA-256.

use crate::domain::ports::UpdaterPort;
use crate::domain::update::{
    extract_expected_sha256, is_newer_version, normalize_version, sha256_hex, UpdateInfo,
    UpdateOutcome,
};
use crate::infrastructure::config::paths::config_dir;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_RELEASE_API: &str = "https://api.github.com/repos/FAJRIAG/ferox/releases/latest";
const DEFAULT_DOWNLOAD_BASE: &str = "https://github.com/FAJRIAG/ferox/releases/download";
const DEFAULT_RELEASES_PAGE: &str = "https://github.com/FAJRIAG/ferox/releases";
const CACHE_TTL_SECS: u64 = 2 * 60 * 60; // 2 jam

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCacheRecord {
    checked_at: u64,
    tag_name: String,
    release_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseDto {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

pub struct GithubUpdater {
    check_http: Client,
    download_http: Client,
    current_version: String,
}

impl Default for GithubUpdater {
    fn default() -> Self {
        Self::new()
    }
}

impl GithubUpdater {
    pub fn new() -> Self {
        Self::with_current_version(env!("CARGO_PKG_VERSION"))
    }

    pub fn with_current_version(version: &str) -> Self {
        let ua = format!("ferox/{version}");
        let check_http = Client::builder()
            .user_agent(&ua)
            .timeout(Duration::from_secs(4))
            .build()
            .unwrap_or_else(|_| Client::new());
        let download_http = Client::builder()
            .user_agent(&ua)
            .timeout(Duration::from_secs(120))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            check_http,
            download_http,
            current_version: normalize_version(version),
        }
    }

    fn api_url() -> String {
        env::var("FEROX_UPDATE_API")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_RELEASE_API.to_string())
    }

    fn download_base() -> String {
        env::var("FEROX_UPDATE_DOWNLOAD_BASE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim_end_matches('/').to_string())
            .unwrap_or_else(|| DEFAULT_DOWNLOAD_BASE.to_string())
    }

    fn cache_path() -> PathBuf {
        config_dir().join("update-check.json")
    }

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn read_cache() -> Option<UpdateCacheRecord> {
        let raw = fs::read_to_string(Self::cache_path()).ok()?;
        serde_json::from_str(&raw).ok()
    }

    fn write_cache(rec: &UpdateCacheRecord) {
        let path = Self::cache_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(rec) {
            let _ = fs::write(path, json);
        }
    }

    fn to_update_info(&self, tag_name: &str, release_url: &str) -> Option<UpdateInfo> {
        if !is_newer_version(&self.current_version, tag_name) {
            return None;
        }
        let latest = normalize_version(tag_name);
        let url = if release_url.trim().is_empty() {
            format!("{DEFAULT_RELEASES_PAGE}/tag/{tag_name}")
        } else {
            release_url.to_string()
        };
        Some(UpdateInfo {
            current_version: self.current_version.clone(),
            latest_version: latest,
            tag_name: tag_name.trim().to_string(),
            release_url: url,
        })
    }

    async fn fetch_latest_release(&self) -> Result<(String, String)> {
        let resp = self
            .check_http
            .get(Self::api_url())
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .context("gagal menghubungi server rilis GitHub")?;
        if !resp.status().is_success() {
            bail!("GitHub Releases API mengembalikan HTTP {}", resp.status());
        }
        let dto: GithubReleaseDto = resp
            .json()
            .await
            .context("respons JSON rilis GitHub tidak valid")?;
        if dto.draft || dto.prerelease {
            return Ok((self.current_version.clone(), dto.html_url));
        }
        let rec = UpdateCacheRecord {
            checked_at: Self::now_secs(),
            tag_name: dto.tag_name.clone(),
            release_url: dto.html_url.clone(),
        };
        Self::write_cache(&rec);
        Ok((dto.tag_name, dto.html_url))
    }

    fn detect_platform_asset() -> Result<(&'static str, &'static str, &'static str)> {
        match (env::consts::OS, env::consts::ARCH) {
            ("macos", "aarch64") => Ok(("aarch64-apple-darwin", "tar.gz", "ferox")),
            ("macos", "x86_64") => Ok(("x86_64-apple-darwin", "tar.gz", "ferox")),
            ("linux", "x86_64") => Ok(("x86_64-unknown-linux-gnu", "tar.gz", "ferox")),
            ("linux", "aarch64") => Ok(("aarch64-unknown-linux-gnu", "tar.gz", "ferox")),
            ("windows", "x86_64") => Ok(("x86_64-pc-windows-msvc", "zip", "ferox.exe")),
            (os, arch) => bail!(
                "self-update otomatis belum tersedia untuk {os}/{arch}; gunakan `cargo install --git https://github.com/FAJRIAG/ferox ferox`"
            ),
        }
    }

    fn resolve_target_binary() -> Result<PathBuf> {
        if let Ok(custom) = env::var("FEROX_UPDATE_BIN_PATH") {
            if !custom.trim().is_empty() {
                return Ok(PathBuf::from(custom));
            }
        }
        let exe = env::current_exe().context("tidak dapat menentukan lokasi binary ferox saat ini")?;
        Ok(fs::canonicalize(&exe).unwrap_or(exe))
    }

    fn extract_archive(archive_path: &Path, ext: &str, out_dir: &Path) -> Result<()> {
        if ext == "tar.gz" {
            let out = Command::new("tar")
                .arg("-xzf")
                .arg(archive_path)
                .arg("-C")
                .arg(out_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output()
                .context("gagal menjalankan `tar` untuk mengekstrak arsip update")?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                bail!(
                    "`tar` gagal mengekstrak arsip update (exit {:?}): {}",
                    out.status.code(),
                    err.trim()
                );
            }
            return Ok(());
        }
        if ext == "zip" {
            let ps_cmd = format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                archive_path.display().to_string().replace('\'', "''"),
                out_dir.display().to_string().replace('\'', "''"),
            );
            let status = Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", &ps_cmd])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .context("gagal menjalankan PowerShell `Expand-Archive`")?;
            if !status.success() {
                bail!("gagal mengekstrak arsip .zip update");
            }
            return Ok(());
        }
        bail!("format arsip tidak didukung: {ext}")
    }

    fn replace_binary_atomically(extracted_bin: &Path, target_bin: &Path) -> Result<()> {
        let parent = target_bin
            .parent()
            .ok_or_else(|| anyhow!("lokasi binary target tidak valid: {}", target_bin.display()))?;
        fs::create_dir_all(parent)
            .with_context(|| format!("tidak punya izin membuat direktori {}", parent.display()))?;

        let pid = std::process::id();
        let staged = parent.join(format!(".ferox.staged.{pid}"));
        fs::copy(extracted_bin, &staged).with_context(|| {
            format!(
                "tidak punya izin menulis ke {} (cek permission direktori instalasi)",
                parent.display()
            )
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&staged, fs::Permissions::from_mode(0o755));
        }

        #[cfg(windows)]
        {
            let backup = target_bin.with_extension("old.exe");
            let _ = fs::remove_file(&backup);
            if target_bin.exists() {
                fs::rename(target_bin, &backup).with_context(|| {
                    format!("gagal memindahkan binary aktif {}", target_bin.display())
                })?;
            }
            if let Err(e) = fs::rename(&staged, target_bin) {
                let _ = fs::rename(&backup, target_bin);
                let _ = fs::remove_file(&staged);
                return Err(e).context("gagal memasang binary ferox baru");
            }
        }

        #[cfg(not(windows))]
        {
            if let Err(e) = fs::rename(&staged, target_bin) {
                let _ = fs::remove_file(&staged);
                return Err(e).with_context(|| {
                    format!("gagal mengganti binary di {}", target_bin.display())
                });
            }
        }

        Ok(())
    }
}

#[async_trait]
impl UpdaterPort for GithubUpdater {
    async fn check_update(&self, force: bool) -> Result<Option<UpdateInfo>> {
        if !force && env::var("FEROX_NO_UPDATE_CHECK").as_deref() == Ok("1") {
            return Ok(None);
        }
        if !force {
            if let Some(cached) = Self::read_cache() {
                if Self::now_secs().saturating_sub(cached.checked_at) < CACHE_TTL_SECS {
                    return Ok(self.to_update_info(&cached.tag_name, &cached.release_url));
                }
            }
        }
        let (tag_name, release_url) = self.fetch_latest_release().await?;
        Ok(self.to_update_info(&tag_name, &release_url))
    }

    async fn self_update(&self) -> Result<UpdateOutcome> {
        let target_bin = Self::resolve_target_binary()?;
        let Some(info) = self.check_update(true).await? else {
            return Ok(UpdateOutcome {
                updated: false,
                from_version: self.current_version.clone(),
                to_version: self.current_version.clone(),
                binary_path: target_bin.display().to_string(),
                message: format!(
                    "ferox v{} sudah versi paling baru ✓",
                    self.current_version
                ),
            });
        };

        let (target_triple, ext, bin_filename) = Self::detect_platform_asset()?;
        let archive_name = format!("ferox-{target_triple}.{ext}");
        let base = Self::download_base();
        let archive_url = format!("{base}/{}/{archive_name}", info.tag_name);
        let sums_url = format!("{base}/{}/SHA256SUMS.txt", info.tag_name);

        let archive_resp = self
            .download_http
            .get(&archive_url)
            .send()
            .await
            .with_context(|| format!("gagal mengunduh {archive_url}"))?;
        if !archive_resp.status().is_success() {
            bail!(
                "arsip rilis {} belum siap (HTTP {}) — coba lagi sebentar lagi",
                archive_name,
                archive_resp.status()
            );
        }
        let archive_bytes = archive_resp
            .bytes()
            .await
            .context("gagal membaca byte arsip update")?;

        // Verifikasi SHA-256 wajib (kecuali FEROX_ALLOW_UNVERIFIED_UPDATE=1 diset eksplisit)
        let allow_unverified = env::var("FEROX_ALLOW_UNVERIFIED_UPDATE").ok().as_deref() == Some("1");
        let sums_res = self.download_http.get(&sums_url).send().await;
        match sums_res {
            Ok(sums_resp) if sums_resp.status().is_success() => {
                let sums_text = sums_resp
                    .text()
                    .await
                    .context("gagal membaca SHA256SUMS.txt")?;
                match extract_expected_sha256(&sums_text, &archive_name) {
                    Some(expected) => {
                        let actual = sha256_hex(&archive_bytes);
                        if actual != expected {
                            bail!(
                                "verifikasi SHA-256 gagal untuk {archive_name}! expected={expected}, actual={actual}"
                            );
                        }
                    }
                    None if !allow_unverified => {
                        bail!("entri SHA-256 untuk {archive_name} tidak ditemukan di SHA256SUMS.txt");
                    }
                    None => {}
                }
            }
            Ok(resp) if !allow_unverified => {
                bail!(
                    "gagal mengunduh SHA256SUMS.txt (HTTP {}) untuk verifikasi integritas",
                    resp.status()
                );
            }
            Err(e) if !allow_unverified => {
                return Err(e).context("gagal mengunduh SHA256SUMS.txt untuk verifikasi integritas");
            }
            _ => {}
        }

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let tmp_dir = env::temp_dir().join(format!(
            "ferox-self-update-{}-{}-{}",
            std::process::id(),
            Self::now_secs(),
            nanos
        ));
        fs::create_dir(&tmp_dir).context("gagal membuat direktori sementara update yang aman")?;
        let archive_path = tmp_dir.join(&archive_name);

        let result = (|| -> Result<()> {
            fs::write(&archive_path, &archive_bytes)?;
            Self::extract_archive(&archive_path, ext, &tmp_dir)?;
            let extracted_bin = tmp_dir.join(bin_filename);
            if !extracted_bin.is_file() {
                bail!("binary `{bin_filename}` tidak ditemukan di dalam arsip rilis");
            }
            Self::replace_binary_atomically(&extracted_bin, &target_bin)?;
            Ok(())
        })();

        let _ = fs::remove_dir_all(&tmp_dir);
        result?;

        // Segarkan cache lokal ke versi baru agar banner update tidak muncul lagi setelah restart
        Self::write_cache(&UpdateCacheRecord {
            checked_at: Self::now_secs(),
            tag_name: info.tag_name.clone(),
            release_url: info.release_url.clone(),
        });

        Ok(UpdateOutcome {
            updated: true,
            from_version: self.current_version.clone(),
            to_version: info.latest_version.clone(),
            binary_path: target_bin.display().to_string(),
            message: format!(
                "✓ Berhasil memperbarui ferox v{} → v{} ({})\nRestart ferox untuk menjalankan versi terbaru.",
                self.current_version,
                info.latest_version,
                target_bin.display()
            ),
        })
    }
}
