//! Domain Policy — seluruh aturan keamanan murni (risiko command, kebijakan sandbox,
//! sanitasi env rahasia, dan validasi URL anti-SSRF).

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;
use url::Url;

/// Aturan izin granular per proyek/global (`permissions.json`).
/// Pola mendukung exact/prefix (mis. `"git status"`) atau wildcard `*` (mis. `"cargo *"`, `"rm -rf *"`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PermissionRules {
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub deny: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionDecision {
    Allow,
    Ask,
    Deny(String),
}

pub fn matches_command_pattern(command: &str, pattern: &str) -> bool {
    let cmd = command.trim();
    let pat = pattern.trim();
    if cmd.is_empty() || pat.is_empty() {
        return false;
    }
    if pat == "*" {
        return true;
    }
    if let Some(prefix) = pat.strip_suffix('*') {
        let p = prefix.trim_end();
        if p.is_empty() {
            return true;
        }
        return cmd == p || cmd.starts_with(prefix);
    }
    if pat.contains('*') {
        let mut regex_str = String::from("^");
        for ch in pat.chars() {
            if ch == '*' {
                regex_str.push_str(".*");
            } else {
                regex_str.push_str(&regex::escape(&ch.to_string()));
            }
        }
        regex_str.push('$');
        return Regex::new(&regex_str).map(|r| r.is_match(cmd)).unwrap_or(false);
    }
    cmd == pat || cmd.starts_with(&format!("{pat} "))
}

/// Evaluasi kebijakan izin perintah bash (`deny` selalu menang atas `allow`).
pub fn evaluate_bash_permission(command: &str, rules: &PermissionRules) -> PermissionDecision {
    for pat in &rules.deny {
        if matches_command_pattern(command, pat) {
            return PermissionDecision::Deny(format!(
                "BLOCKED by permission rule (deny: \"{pat}\")"
            ));
        }
    }
    for pat in &rules.allow {
        if matches_command_pattern(command, pat) {
            return PermissionDecision::Allow;
        }
    }
    if is_risky_command(command) {
        PermissionDecision::Ask
    } else {
        PermissionDecision::Allow
    }
}

fn risky_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\brm\s+-[rf]|mkfs|dd\s+if=|shutdown|reboot|:\(\)\{|chmod\s+-R\s+777\s+/|git\s+push\s+--force|git\s+reset\s+--hard|git\s+clean\s+-[a-z]*f|\bsudo\b|curl[^|]*\|\s*(ba)?sh",
        )
        .unwrap()
    })
}

fn secret_env_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(API_KEY|SECRET|TOKEN|PASSWORD|PASSWD|PRIVATE_KEY|CREDENTIAL|AUTH_KEY|SESSION_KEY|^AWS_|^GH_|^GITHUB_|^NPM_|^OPENAI_|^ANTHROPIC_|^GEMINI_|^GROQ_|^DEEPSEEK_|^OPENROUTER_)",
        )
        .unwrap()
    })
}

fn sandbox_deny_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(^|[;&|\s])sudo\b|(~|\$HOME|/Users/[^/\s]+|/home/[^/\s]+)/\.(ssh|aws|gnupg|netrc)\b|/etc/(shadow|sudoers)\b|\bid_(rsa|ed25519)\b",
        )
        .unwrap()
    })
}

pub fn is_risky_command(command: &str) -> bool {
    risky_re().is_match(command)
}

pub fn check_sandbox_policy(command: &str) -> Option<&'static str> {
    if sandbox_deny_re().is_match(command) {
        Some("SANDBOX BLOCKED: access to sensitive credential paths or sudo is not allowed in sandbox mode")
    } else {
        None
    }
}

pub fn sanitized_env<I, K, V>(base_env: I) -> HashMap<String, String>
where
    I: IntoIterator<Item = (K, V)>,
    K: Into<String>,
    V: Into<String>,
{
    let mut clean = HashMap::new();
    for (k, v) in base_env {
        let ks = k.into();
        if !secret_env_re().is_match(&ks) {
            clean.insert(ks, v.into());
        }
    }
    clean
}

/// Cek apakah hostname mengarah ke loopback, jaringan privat RFC1918, atau link-local.
pub fn is_private_host(hostname: &str) -> bool {
    let h = hostname.trim().to_lowercase();
    let h = h.trim_start_matches('[').trim_end_matches(']');
    if h.is_empty() {
        return true;
    }
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h == "0.0.0.0" {
        return true;
    }
    if h.contains(':')
        && (h == "::1"
            || h == "::"
            || h.starts_with("fe80:")
            || h.starts_with("fc")
            || h.starts_with("fd")
            || h.starts_with("::ffff:"))
    {
        return true;
    }
    if h.chars().all(|c| c.is_ascii_digit())
        || (h.starts_with("0x") && h[2..].chars().all(|c| c.is_ascii_hexdigit()))
    {
        return true;
    }
    let parts: Vec<&str> = h.split('.').collect();
    if parts.len() == 4 {
        if let (Ok(a), Ok(b), Ok(_), Ok(_)) = (
            parts[0].parse::<u8>(),
            parts[1].parse::<u8>(),
            parts[2].parse::<u8>(),
            parts[3].parse::<u8>(),
        ) {
            if a == 0 || a == 10 || a == 127 {
                return true;
            }
            if a == 169 && b == 254 {
                return true;
            }
            if a == 192 && b == 168 {
                return true;
            }
            if a == 172 && (16..=31).contains(&b) {
                return true;
            }
            if a == 100 && (64..=127).contains(&b) {
                return true;
            }
        }
    }
    false
}

/// Validasi URL publik (hanya http/https + blokir host privat kecuali `allow_private`).
pub fn validate_url(raw_url: &str, allow_private: bool) -> Result<Url, String> {
    let u = Url::parse(raw_url.trim()).map_err(|_| format!("Invalid URL: {raw_url}"))?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return Err(format!(
            "Unsupported URL protocol: {}: (only http/https allowed)",
            u.scheme()
        ));
    }
    let host = u.host_str().unwrap_or("");
    if !allow_private && is_private_host(host) {
        return Err(format!("Blocked private/loopback host: {host}"));
    }
    Ok(u)
}
