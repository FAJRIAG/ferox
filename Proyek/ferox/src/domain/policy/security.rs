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

/// Mode izin sesi (ala T3 Code):
/// - `Supervised`  : semua aksi berisiko dikonfirmasi ke user.
/// - `AutoAcceptEdits`: tulis/edit file otomatis disetujui; bash risky tetap ditanya.
/// - `FullAccess`  : tanpa prompt — aturan `deny` eksplisit & sandbox policy tetap berlaku.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    Supervised,
    AutoAcceptEdits,
    FullAccess,
}

impl PermissionMode {
    /// Parse dari preferensi tersimpan / argumen `/mode`.
    /// `"confirm"` & `"auto"` dipertahankan demi kompatibilitas nilai lama.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "supervised" | "confirm" | "ask" => Some(Self::Supervised),
            "auto-edit" | "auto_edit" | "autoedit" | "edit" => Some(Self::AutoAcceptEdits),
            "auto" | "full" | "full-access" | "fullaccess" | "yolo" => Some(Self::FullAccess),
            _ => None,
        }
    }

    /// Nilai yang disimpan ke `prefs.mode` (kompatibel dengan TUI lama).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Supervised => "confirm",
            Self::AutoAcceptEdits => "auto-edit",
            Self::FullAccess => "auto",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Supervised => "Supervised — semua aksi berisiko dikonfirmasi",
            Self::AutoAcceptEdits => "Auto-accept edits — edit file otomatis, bash risky ditanya",
            Self::FullAccess => "Full access — tanpa prompt (deny & sandbox tetap berlaku)",
        }
    }

    pub fn allows_auto_edit(&self) -> bool {
        !matches!(self, Self::Supervised)
    }

    pub fn auto_approves_bash(&self) -> bool {
        matches!(self, Self::FullAccess)
    }
}

/// `evaluate_bash_permission` + pelonggaran sesuai mode izin sesi.
/// Aturan `deny` eksplisit tetap SELALU menang di semua mode.
pub fn evaluate_bash_permission_with_mode(
    command: &str,
    rules: &PermissionRules,
    mode: PermissionMode,
) -> PermissionDecision {
    match evaluate_bash_permission(command, rules) {
        PermissionDecision::Ask if mode.auto_approves_bash() => PermissionDecision::Allow,
        other => other,
    }
}

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

fn collapse_inline_ws(s: &str) -> String {
    s.lines()
        .map(|l| {
            l.split([' ', '\t'])
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn split_shell_segments(command: &str) -> Vec<String> {
    let mut segs = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && !in_single {
            cur.push(c);
            if let Some(n) = chars.next() {
                cur.push(n);
            }
            continue;
        }
        if c == '\'' && !in_double {
            in_single = !in_single;
            cur.push(c);
            continue;
        }
        if c == '"' && !in_single {
            in_double = !in_double;
            cur.push(c);
            continue;
        }
        if !in_single && !in_double {
            if c == ';' || c == '\n' {
                let t = cur.trim();
                if !t.is_empty() {
                    segs.push(t.to_string());
                }
                cur.clear();
                continue;
            }
            if c == '|' {
                if chars.peek() == Some(&'|') {
                    chars.next();
                }
                let t = cur.trim();
                if !t.is_empty() {
                    segs.push(t.to_string());
                }
                cur.clear();
                continue;
            }
            if c == '&' {
                if chars.peek() == Some(&'&') {
                    chars.next();
                    let t = cur.trim();
                    if !t.is_empty() {
                        segs.push(t.to_string());
                    }
                    cur.clear();
                    continue;
                }
                // `&` tunggal = operator background bila diikuti spasi/tab/akhir
                // command; `2>&1` dan `&>file` bukan pemisah segmen.
                if matches!(chars.peek(), None | Some(' ') | Some('\t')) {
                    let t = cur.trim();
                    if !t.is_empty() {
                        segs.push(t.to_string());
                    }
                    cur.clear();
                    continue;
                }
            }
        }
        cur.push(c);
    }
    let t = cur.trim();
    if !t.is_empty() {
        segs.push(t.to_string());
    }
    segs
}

pub fn matches_command_pattern(command: &str, pattern: &str) -> bool {
    let cmd = collapse_inline_ws(command.trim());
    let pat = collapse_inline_ws(pattern.trim());
    if cmd.is_empty() || pat.is_empty() {
        return false;
    }
    if pat == "*" || pat == "**" {
        return true;
    }
    if let Some(prefix) = pat.strip_suffix('*') {
        if !prefix.contains('*') {
            let p = prefix.trim_end();
            if p.is_empty() {
                return true;
            }
            return cmd == p || cmd.starts_with(prefix);
        }
    }
    if pat.contains('*') {
        let mut regex_str = String::from("(?s)^");
        for ch in pat.chars() {
            if ch == '*' {
                regex_str.push_str(".*");
            } else {
                regex_str.push_str(&regex::escape(&ch.to_string()));
            }
        }
        regex_str.push('$');
        return Regex::new(&regex_str).map(|r| r.is_match(&cmd)).unwrap_or(false);
    }
    cmd == pat
        || cmd
            .strip_prefix(&pat)
            .is_some_and(|rest| rest.starts_with(char::is_whitespace))
}

/// Isi command substitution (`$(...)` / backtick) — disembunyikan dari split segmen
/// biasa, jadi harus diekstrak terpisah agar deny/risky check tetap melihatnya.
fn substitution_payloads(command: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\$\(([^()]*)\)|`([^`]*)`").unwrap())
        .captures_iter(command)
        .filter_map(|c| c.get(1).or_else(|| c.get(2)))
        .filter_map(|m| {
            let t = m.as_str().trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        })
        .collect()
}

/// Evaluasi kebijakan izin perintah bash (`deny` selalu menang atas `allow`).
pub fn evaluate_bash_permission(command: &str, rules: &PermissionRules) -> PermissionDecision {
    let mut segments = split_shell_segments(command);
    segments.extend(substitution_payloads(command));
    for pat in &rules.deny {
        if matches_command_pattern(command, pat)
            || segments.iter().any(|s| matches_command_pattern(s, pat))
        {
            return PermissionDecision::Deny(format!(
                "BLOCKED by permission rule (deny: \"{pat}\")"
            ));
        }
    }
    let matches_allow = |c: &str| rules.allow.iter().any(|pat| matches_command_pattern(c, pat));
    if matches_allow(command) {
        let multi_risky = segments.len() > 1
            && segments
                .iter()
                .any(|seg| is_risky_command(seg) && !matches_allow(seg));
        if !multi_risky {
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
            r"\brm\s+-[rf]|\brm\s+--(?:recursive|force)\b|mkfs|dd\s+if=|shutdown|reboot|:\(\)\{|chmod\s+-R\s+777\s+/|git\s+push\s+(?:--force(?:-with-lease)?\b|-[a-z]*f\b)|git\s+reset\s+--hard|git\s+clean\s+-[a-z]*f|\bsudo\b|\bcurl\b[^|]*\|\s*(?:ba|z|da|k)?sh\b|\bwget\b[^|]*\|\s*(?:ba|z|da|k)?sh\b|\bfind\s+[^;&|]*-delete\b",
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
            r#"(^|[;&|\s(`\x27"\\])(?:/[^\s;&|]*\/)?sudo\b|(~|\$\{?HOME\}?|/(?:Users|home)/[^\s;]+)/(?:[^\s;]*/)?\.(ssh|aws|gnupg|netrc)\b|/etc/(?:\./)*?(shadow|sudoers)\b|\bid_(rsa|ed25519)\b"#,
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

fn parse_numeric_octet_or_hex(part: &str) -> Option<u32> {
    if part.is_empty() {
        return None;
    }
    if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        return u32::from_str_radix(hex, 16).ok();
    }
    if part.len() > 1 && part.starts_with('0') {
        if !part.chars().all(|c| ('0'..='7').contains(&c)) {
            return None;
        }
        return u32::from_str_radix(part, 8).ok();
    }
    if !part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    part.parse::<u32>().ok()
}

pub fn is_private_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a == 0
        || a == 10
        || a == 127
        || (a == 169 && b == 254)
        || (a == 192 && b == 168)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 198 && (18..=19).contains(&b))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224
}

pub fn is_private_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return true;
    }
    let s = ip.segments();
    if (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80 {
        return true;
    }
    if let Some(v4) = ip.to_ipv4() {
        if is_private_ipv4(v4) {
            return true;
        }
    }
    // NAT64 64:ff9b::/96 -> embedded IPv4
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        let embedded = u32::from(s[6]) << 16 | u32::from(s[7]);
        return is_private_ipv4(Ipv4Addr::from(embedded));
    }
    false
}

pub fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_ipv4(v4),
        IpAddr::V6(v6) => is_private_ipv6(v6),
    }
}

/// Cek apakah hostname mengarah ke loopback, jaringan privat RFC1918, atau link-local.
pub fn is_private_host(hostname: &str) -> bool {
    let h = hostname.trim().to_ascii_lowercase();
    let h = h.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
    if h.is_empty() {
        return true;
    }
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h == "0.0.0.0" {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_private_ip(ip);
    }
    let parts: Vec<&str> = h.split('.').collect();
    if (1..=4).contains(&parts.len()) {
        if let Some(nums) = parts
            .iter()
            .map(|p| parse_numeric_octet_or_hex(p))
            .collect::<Option<Vec<u32>>>()
        {
            let v4 = match nums.as_slice() {
                [val] => Some(Ipv4Addr::from(*val)),
                [a, rest] if *a <= 255 && *rest <= 0x00ff_ffff => {
                    Some(Ipv4Addr::from((a << 24) | rest))
                }
                [a, b, rest] if *a <= 255 && *b <= 255 && *rest <= 0xffff => {
                    Some(Ipv4Addr::from((a << 24) | (b << 16) | rest))
                }
                [a, b, c, d] if *a <= 255 && *b <= 255 && *c <= 255 && *d <= 255 => {
                    Some(Ipv4Addr::new(*a as u8, *b as u8, *c as u8, *d as u8))
                }
                _ => None,
            };
            return v4.map(is_private_ipv4).unwrap_or(true);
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
