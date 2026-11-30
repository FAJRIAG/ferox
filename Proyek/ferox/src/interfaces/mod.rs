//! Layer 4: Interfaces (Delivery adapters & Composition Root).

pub mod cli;
pub mod headless;
pub mod repl;
pub mod tui;

use crate::application::agent_session::AgentSession;
use std::io::Write;
use std::process::{Command, Stdio};

/// Normalisasi teks tempelan dari clipboard/terminal agar `\r\n`/`\r` menjadi `\n`,
/// karakter cetak serta `\n`/`\t` dipertahankan utuh, dan kontrol tak-tercetak/NUL dibersihkan.
pub fn normalize_pasted_text(raw: &str) -> String {
    let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
    unified
        .chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .collect()
}

/// Encode teks ke sequence OSC 52 agar terminal/SSH tetap bisa menyalin clipboard meski tanpa utilitas OS.
pub fn encode_osc52_copy(text: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = text.as_bytes();
    let mut b64 = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        let n = (b0 << 16) | (b1 << 8) | b2;
        b64.push(TABLE[(n >> 18) & 0x3f] as char);
        b64.push(TABLE[(n >> 12) & 0x3f] as char);
        b64.push(if chunk.len() > 1 { TABLE[(n >> 6) & 0x3f] as char } else { '=' });
        b64.push(if chunk.len() > 2 { TABLE[n & 0x3f] as char } else { '=' });
    }
    format!("\x1b]52;c;{b64}\x07")
}

/// Salin teks ke clipboard OS (macOS `pbcopy`, Windows `clip`, Linux `wl-copy`/`xclip`/`xsel`).
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else if cfg!(target_os = "windows") {
        &[("clip", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };

    for (bin, args) in candidates {
        if let Ok(mut child) = Command::new(bin)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if let Ok(status) = child.wait() {
                if status.success() {
                    return Ok(());
                }
            }
        }
    }
    Err("tidak menemukan utilitas clipboard (pbcopy/wl-copy/xclip)".to_string())
}

/// Baca teks dari clipboard OS untuk fallback `Ctrl+V` / `Alt+V` di terminal yang tidak mengirim bracketed paste.
pub fn paste_from_clipboard() -> Result<String, String> {
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbpaste", &[])]
    } else if cfg!(target_os = "windows") {
        &[("powershell", &["-NoProfile", "-NonInteractive", "-Command", "Get-Clipboard -Raw"])]
    } else {
        &[
            ("wl-paste", &["-n"]),
            ("xclip", &["-o", "-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--output"]),
        ]
    };

    for (bin, args) in candidates {
        if let Ok(out) = Command::new(bin)
            .args(*args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
            }
        }
    }
    Err("tidak dapat membaca clipboard OS (pbpaste/wl-paste/xclip)".to_string())
}

/// Ringkasan sesi yang dicetak saat keluar (`/q`, `/quit`, `/exit`, `Ctrl+C`, `Ctrl+D`)
/// agar pengguna bisa langsung melanjutkan sesi dengan copy-paste perintah `--resume`.
#[derive(Debug, Clone, Default)]
pub struct ExitSessionSummary {
    pub session_id: String,
    pub turns: usize,
    pub usage: String,
    pub preview: Option<String>,
    /// Sesi tersimpan terbaru pada cwd jika pengguna keluar sebelum mengirim pesan baru.
    pub fallback_recent: Option<(String, String, usize)>,
}

pub fn build_exit_summary(session: &AgentSession) -> ExitSessionSummary {
    let turns = session.messages.iter().filter(|m| m.role == "user").count();
    let preview = session
        .messages
        .iter()
        .find(|m| m.role == "user")
        .and_then(|m| m.content.as_deref())
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty());

    let fallback_recent = if turns == 0 {
        let cwd_str = session.cwd.to_string_lossy();
        session
            .ports
            .sessions
            .list(Some(&cwd_str), 1)
            .into_iter()
            .next()
            .map(|s| (s.id, s.preview, s.turns))
    } else {
        None
    };

    ExitSessionSummary {
        session_id: session.id.clone(),
        turns,
        usage: session.usage.format_footer(&session.messages),
        preview,
        fallback_recent,
    }
}

pub fn print_exit_session_summary(summary: &ExitSessionSummary, is_repl: bool) {
    const CYAN_BOLD: &str = "\x1b[1;36m";
    const GREEN: &str = "\x1b[32m";
    const DIM: &str = "\x1b[2m";
    const RESET: &str = "\x1b[0m";

    let repl_flag = if is_repl { "--repl " } else { "" };

    if summary.turns > 0 {
        let preview_part = summary
            .preview
            .as_deref()
            .map(|p| {
                let clip: String = p.chars().take(48).collect();
                format!(" — \"{clip}\"")
            })
            .unwrap_or_default();
        println!(
            "\n{GREEN}Sesi tersimpan{RESET} : {} {DIM}({} turn · {}{preview_part}){RESET}",
            summary.session_id, summary.turns, summary.usage
        );
        println!(
            "Lanjutkan sesi : {CYAN_BOLD}ferox {repl_flag}--resume {}{RESET}",
            summary.session_id
        );
        println!(
            "{DIM}                 (atau cepat: ferox {repl_flag}-r){RESET}"
        );
    } else if let Some((ref id, ref prev, turns)) = summary.fallback_recent {
        let clip: String = prev.chars().take(48).collect();
        let prev_part = if clip.is_empty() {
            String::new()
        } else {
            format!(" — \"{clip}\"")
        };
        println!(
            "\n{DIM}Sesi terakhir  : {id} ({turns} turn{prev_part}){RESET}"
        );
        println!(
            "Lanjutkan sesi : {CYAN_BOLD}ferox {repl_flag}--resume {id}{RESET}"
        );
    } else {
        println!("\n{DIM}Keluar dari ferox (belum ada sesi tersimpan).{RESET}");
    }
}
