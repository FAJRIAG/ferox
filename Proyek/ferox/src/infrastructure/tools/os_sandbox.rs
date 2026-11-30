//! Infrastructure OS Sandbox — async streaming `run_bash` (macOS Seatbelt / Linux bwrap / policy-only)
//! dengan process-group kill pada timeout agar subprocess turunan tidak menggantung.

use crate::domain::policy::security::{check_sandbox_policy, sanitized_env};
use crate::domain::ports::{OutputFn, ShellRunnerPort};
use async_trait::async_trait;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::mpsc;

pub struct OsShellRunner;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxBackend {
    MacosSeatbelt,
    LinuxBwrap,
    PolicyOnly,
}

impl SandboxBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MacosSeatbelt => "macos-seatbelt",
            Self::LinuxBwrap => "linux-bwrap",
            Self::PolicyOnly => "policy-only",
        }
    }
}

pub fn detect_sandbox_backend() -> SandboxBackend {
    static CACHED: OnceLock<SandboxBackend> = OnceLock::new();
    *CACHED.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            if Path::new("/usr/bin/sandbox-exec").exists() {
                let ok = std::process::Command::new("/usr/bin/sandbox-exec")
                    .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok {
                    return SandboxBackend::MacosSeatbelt;
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            let ok = std::process::Command::new("which")
                .arg("bwrap")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                return SandboxBackend::LinuxBwrap;
            }
        }
        SandboxBackend::PolicyOnly
    })
}

fn sb_str(p: &Path) -> String {
    let s = p.to_string_lossy();
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn safe_realpath(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn sandbox_tmp_dir() -> PathBuf {
    let dir = safe_realpath(&env::temp_dir()).join("ferox-sandbox-tmp");
    let _ = fs::create_dir_all(&dir);
    safe_realpath(&dir)
}

pub fn build_seatbelt_profile(cwd: &Path, tmp_dir: &Path) -> String {
    let real_cwd = safe_realpath(cwd);
    let home = env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/"));
    let real_home = safe_realpath(&home);
    [
        "(version 1)".to_string(),
        "(allow default)".to_string(),
        "(deny file-read*".to_string(),
        format!("  (subpath {})", sb_str(&real_home.join(".ssh"))),
        format!("  (subpath {})", sb_str(&real_home.join(".aws"))),
        format!("  (subpath {})", sb_str(&real_home.join(".gnupg"))),
        format!("  (literal {}))", sb_str(&real_home.join(".netrc"))),
        "(deny file-write*)".to_string(),
        "(allow file-write*".to_string(),
        format!("  (subpath {})", sb_str(&real_cwd)),
        format!("  (subpath {})", sb_str(tmp_dir)),
        "  (literal \"/dev/null\")".to_string(),
        "  (literal \"/dev/zero\")".to_string(),
        "  (literal \"/dev/tty\")".to_string(),
        "  (literal \"/dev/stdout\")".to_string(),
        "  (literal \"/dev/stderr\"))".to_string(),
    ]
    .join("\n")
}

fn kill_process_tree(pid: u32, force: bool) {
    #[cfg(unix)]
    {
        let sig = if force { libc::SIGKILL } else { libc::SIGTERM };
        unsafe {
            libc::kill(-(pid as i32), sig);
        }
    }
    #[cfg(windows)]
    {
        let _ = force;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (pid, force);
}

fn default_shell(command: &str) -> (&'static str, Vec<String>) {
    #[cfg(windows)]
    {
        ("cmd", vec!["/C".to_string(), command.to_string()])
    }
    #[cfg(not(windows))]
    {
        ("/bin/sh", vec!["-c".to_string(), command.to_string()])
    }
}

struct ProcessGroupGuard {
    pid: Option<u32>,
    finished: bool,
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        if !self.finished {
            if let Some(p) = self.pid {
                #[cfg(unix)]
                {
                    kill_process_tree(p, false);
                    kill_process_tree(p, true);
                }
                #[cfg(not(unix))]
                {
                    kill_process_tree(p, true);
                }
            }
        }
    }
}

/// Pesan jelas bila direktori kerja sesi sudah dihapus/dipindah (spawn akan gagal ENOENT).
pub fn missing_cwd_error(cwd: &Path) -> Option<String> {
    if cwd.is_dir() {
        return None;
    }
    Some(format!(
        "ERROR: working directory {} no longer exists (deleted or moved). No command was run. \
Tell the user to run `/cd <existing-folder>`, recreate the folder, or restart ferox from an existing folder.",
        cwd.display()
    ))
}

async fn run_spawned(
    bin: &str,
    args: &[String],
    cwd: &Path,
    env_override: Option<HashMap<String, String>>,
    timeout_ms: u64,
    max_bytes: usize,
    mut on_output: Option<OutputFn<'_>>,
) -> String {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    if bin == "cmd" && args.len() == 2 && args[0] == "/C" {
        use std::os::windows::process::CommandExt;
        cmd.as_std_mut()
            .raw_arg("/S")
            .raw_arg("/C")
            .raw_arg(format!("\"{}\"", args[1]));
    } else {
        cmd.args(args);
    }
    #[cfg(not(windows))]
    cmd.args(args);

    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    if let Some(env_map) = env_override {
        cmd.env_clear();
        cmd.envs(env_map);
    }

    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            if let Some(msg) = missing_cwd_error(cwd) {
                return msg;
            }
            return format!("ERROR: failed to start `{bin}` in {}: {e}", cwd.display());
        }
    };
    let pid = child.id();
    let mut pg_guard = ProcessGroupGuard {
        pid,
        finished: false,
    };

    let (tx, mut rx) = mpsc::unbounded_channel::<(bool, Vec<u8>)>();

    if let Some(mut stdout) = child.stdout.take() {
        let tx_out = tx.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            while let Ok(n) = stdout.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let _ = tx_out.send((false, buf[..n].to_vec()));
            }
        });
    }
    if let Some(mut stderr) = child.stderr.take() {
        let tx_err = tx.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let _ = tx_err.send((true, buf[..n].to_vec()));
            }
        });
    }
    drop(tx);

    let mut out_str = String::new();
    let mut err_str = String::new();
    let mut total_bytes = 0usize;
    let mut killed_reason: Option<String> = None;

    let deadline = tokio::time::sleep(Duration::from_millis(timeout_ms));
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            biased;
            _ = &mut deadline, if killed_reason.is_none() => {
                killed_reason = Some(format!("timed out after {}s", timeout_ms / 1000));
                if let Some(p) = pid {
                    kill_process_tree(p, false);
                    #[cfg(unix)]
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        kill_process_tree(p, true);
                    });
                    #[cfg(not(unix))]
                    let _ = child.start_kill();
                } else {
                    let _ = child.start_kill();
                }
            }
            maybe = rx.recv() => {
                let Some((is_err, bytes)) = maybe else { break; };
                total_bytes += bytes.len();
                if total_bytes > max_bytes {
                    if killed_reason.is_none() {
                        killed_reason = Some(format!("output exceeded {}KB", max_bytes / 1024));
                        if let Some(p) = pid {
                            kill_process_tree(p, false);
                            #[cfg(not(unix))]
                            let _ = child.start_kill();
                        } else {
                            let _ = child.start_kill();
                        }
                    }
                    continue;
                }
                let text = String::from_utf8_lossy(&bytes).into_owned();
                if is_err {
                    err_str.push_str(&text);
                } else {
                    out_str.push_str(&text);
                }
                if let Some(cb) = on_output.as_mut() {
                    cb(text);
                }
            }
        }
    }

    let status = tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .ok()
        .and_then(|r| r.ok());
    if status.is_some() {
        pg_guard.finished = true;
    }
    let code = status.and_then(|s| s.code());

    if let Some(reason) = killed_reason {
        let body = format!("{out_str}{err_str}");
        let trimmed = body.trim();
        let code_str = code.map(|c| c.to_string()).unwrap_or_else(|| "?".to_string());
        return if trimmed.is_empty() {
            format!("exit {code_str} ({reason})")
        } else {
            format!("exit {code_str} ({reason})\n{trimmed}")
        };
    }

    if let Some(c) = code.filter(|&c| c != 0) {
        return format!("exit {c}\n{out_str}{err_str}").trim().to_string();
    }
    let combined = format!("{out_str}{err_str}");
    if combined.is_empty() {
        "(no output)".to_string()
    } else {
        combined
    }
}

#[async_trait]
impl ShellRunnerPort for OsShellRunner {
    async fn exec_direct(
        &self,
        command: &str,
        cwd: &Path,
        timeout_ms: u64,
        max_bytes: usize,
        on_output: Option<OutputFn<'_>>,
    ) -> String {
        if let Some(msg) = missing_cwd_error(cwd) {
            return msg;
        }
        let (shell_bin, args) = default_shell(command);
        run_spawned(shell_bin, &args, cwd, None, timeout_ms, max_bytes, on_output).await
    }

    async fn exec_sandboxed(
        &self,
        command: &str,
        cwd: &Path,
        timeout_ms: u64,
        max_bytes: usize,
        on_output: Option<OutputFn<'_>>,
    ) -> String {
        if let Some(blocked) = check_sandbox_policy(command) {
            return blocked.to_string();
        }
        if let Some(msg) = missing_cwd_error(cwd) {
            return msg;
        }
        let backend = detect_sandbox_backend();
        let tmp_dir = sandbox_tmp_dir();
        let mut clean_env = sanitized_env(env::vars());
        clean_env.insert("TMPDIR".to_string(), tmp_dir.to_string_lossy().into_owned());

        match backend {
            SandboxBackend::MacosSeatbelt => {
                let profile = build_seatbelt_profile(cwd, &tmp_dir);
                let args = vec![
                    "-p".to_string(),
                    profile,
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    command.to_string(),
                ];
                run_spawned(
                    "/usr/bin/sandbox-exec",
                    &args,
                    cwd,
                    Some(clean_env),
                    timeout_ms,
                    max_bytes,
                    on_output,
                )
                .await
            }
            SandboxBackend::LinuxBwrap => {
                let real_cwd = safe_realpath(cwd).to_string_lossy().into_owned();
                let real_tmp = tmp_dir.to_string_lossy().into_owned();
                let args = vec![
                    "--ro-bind".into(), "/".into(), "/".into(),
                    "--bind".into(), real_cwd.clone(), real_cwd,
                    "--bind".into(), real_tmp.clone(), real_tmp,
                    "--dev".into(), "/dev".into(),
                    "--proc".into(), "/proc".into(),
                    "/bin/sh".into(), "-c".into(), command.to_string(),
                ];
                run_spawned(
                    "bwrap",
                    &args,
                    cwd,
                    Some(clean_env),
                    timeout_ms,
                    max_bytes,
                    on_output,
                )
                .await
            }
            SandboxBackend::PolicyOnly => {
                let (shell_bin, args) = default_shell(command);
                run_spawned(
                    shell_bin,
                    &args,
                    cwd,
                    Some(clean_env),
                    timeout_ms,
                    max_bytes,
                    on_output,
                )
                .await
            }
        }
    }

    fn format_sandbox_status(&self, enabled: bool) -> String {
        let backend = detect_sandbox_backend().as_str();
        [
            format!(
                "sandbox run_bash: {} (backend: {backend})",
                if enabled { "AKTIF" } else { "nonaktif" }
            ),
            "perlindungan saat aktif: tulis file hanya di cwd, baca ~/.ssh|~/.aws|~/.gnupg ditolak, env rahasia dibersihkan".to_string(),
            "ubah: /sandbox on | /sandbox off".to_string(),
        ]
        .join("\n")
    }
}
