//! Interface CLI — Interactive First-Run Onboarding & Setup Wizard (`agentcli --setup` / `--reset`).
//!
//! Muncul otomatis saat pertama kali dijalankan tanpa `~/.config/agentcli/config.json` pada TTY,
//! atau kapan saja lewat `agentcli --setup` / `agentcli --reset`.

use crate::domain::ports::{LlmPort, UserPreferences};
use crate::infrastructure::config::providers::PROVIDERS;
use crate::infrastructure::llm::openai_client::OpenAiClient;
use anyhow::{anyhow, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use std::env;
use std::io::{self, BufRead, IsTerminal, Write};

const CYAN: &str = "\x1b[36m";
const CYAN_BOLD: &str = "\x1b[1;36m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

fn prompt_line(label: &str) -> Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut buf = String::new();
    let n = io::stdin().lock().read_line(&mut buf)?;
    if n == 0 {
        return Err(anyhow!("setup dibatalkan (EOF)"));
    }
    Ok(buf.trim().to_string())
}

/// Baca API key dengan masking `*` saat di TTY agar kunci tidak tampil mentah di layar.
fn prompt_secret(label: &str) -> Result<String> {
    if !io::stdin().is_terminal() {
        return prompt_line(label);
    }
    print!("{label}");
    io::stdout().flush()?;
    enable_raw_mode()?;
    let mut secret = String::new();
    let result = loop {
        match event::read() {
            Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                    break Err(anyhow!("setup dibatalkan (Ctrl+C)"));
                }
                match key.code {
                    KeyCode::Enter => break Ok(secret.trim().to_string()),
                    KeyCode::Backspace => {
                        if secret.pop().is_some() {
                            print!("\x08 \x08");
                            let _ = io::stdout().flush();
                        }
                    }
                    KeyCode::Char(c)
                        if !key.modifiers.contains(KeyModifiers::CONTROL)
                            && !key.modifiers.contains(KeyModifiers::ALT) =>
                    {
                        secret.push(c);
                        print!("*");
                        let _ = io::stdout().flush();
                    }
                    _ => {}
                }
            }
            Ok(Event::Paste(p)) => {
                let clean = p.trim();
                secret.push_str(clean);
                for _ in clean.chars() {
                    print!("*");
                }
                let _ = io::stdout().flush();
            }
            Err(e) => break Err(e.into()),
            _ => {}
        }
    };
    let _ = disable_raw_mode();
    println!();
    result
}

pub async fn run_setup_wizard() -> Result<UserPreferences> {
    let version = env!("CARGO_PKG_VERSION");
    println!();
    println!("{CYAN_BOLD}◆ agentcli v{version} — Setup Awal{RESET}");
    println!("{DIM}Konfigurasi provider, endpoint, API key, dan model aktif.{RESET}");
    println!("{DIM}Disimpan aman ke ~/.config/agentcli/config.json (chmod 600).{RESET}");
    println!();

    // 1. Pilih provider
    println!("{BOLD}1. Pilih Provider LLM:{RESET}");
    for (i, p) in PROVIDERS.iter().enumerate() {
        let local_tag = if p.env_key.is_none() { " (lokal, tanpa API key)" } else { "" };
        println!(
            "  {CYAN}{:>2}{RESET}. {:<12} {DIM}{}{local_tag}{RESET}",
            i + 1,
            p.name,
            p.base_url
        );
    }
    let custom_idx = PROVIDERS.len() + 1;
    println!(
        "  {CYAN}{:>2}{RESET}. {:<12} {DIM}Endpoint OpenAI-compatible kustom{RESET}",
        custom_idx, "custom"
    );
    println!();

    let prov_pick = prompt_line(&format!(
        "{YELLOW}Pilih nomor/nama provider [1-{custom_idx}] (default 1 = openai): {RESET}"
    ))?;

    let (provider_name, default_base_url, env_key_name, default_model) = if prov_pick.is_empty() {
        let p = &PROVIDERS[0];
        (p.name.to_string(), p.base_url.to_string(), p.env_key, p.default_model.to_string())
    } else if let Ok(n) = prov_pick.parse::<usize>() {
        if n == custom_idx {
            ("custom".to_string(), String::new(), Some("OPENAI_API_KEY"), "gpt-4o-mini".to_string())
        } else if n >= 1 && n <= PROVIDERS.len() {
            let p = &PROVIDERS[n - 1];
            (p.name.to_string(), p.base_url.to_string(), p.env_key, p.default_model.to_string())
        } else {
            return Err(anyhow!("Nomor provider tidak valid: {n}"));
        }
    } else {
        let lc = prov_pick.to_lowercase();
        if lc == "custom" {
            ("custom".to_string(), String::new(), Some("OPENAI_API_KEY"), "gpt-4o-mini".to_string())
        } else if let Some(p) = PROVIDERS.iter().find(|p| p.name == lc) {
            (p.name.to_string(), p.base_url.to_string(), p.env_key, p.default_model.to_string())
        } else {
            return Err(anyhow!("Provider tidak dikenal: {prov_pick}"));
        }
    };

    // 2. Base URL
    println!();
    let base_url = if provider_name == "custom" {
        loop {
            let u = prompt_line(&format!(
                "{BOLD}2. Base URL{RESET} {DIM}(contoh: https://api.example.com/v1){RESET}: "
            ))?;
            if u.starts_with("http://") || u.starts_with("https://") {
                break u;
            }
            println!("{YELLOW}URL harus diawali http:// atau https://{RESET}");
        }
    } else {
        let u = prompt_line(&format!(
            "{BOLD}2. Base URL{RESET} {DIM}(enter = {default_base_url}){RESET}: "
        ))?;
        if u.is_empty() {
            default_base_url
        } else {
            u
        }
    };

    // 3. API Key
    println!();
    let env_present = env_key_name.and_then(|k| env::var(k).ok().filter(|v| !v.is_empty()));
    let (saved_api_key, runtime_api_key) = if env_key_name.is_none() {
        println!("{DIM}3. API Key: tidak diperlukan untuk provider lokal ({provider_name}).{RESET}");
        (None, None)
    } else {
        let hint = match (&env_key_name, &env_present) {
            (Some(k), Some(_)) => format!("(enter = pakai env ${k}, atau ketik key baru)"),
            (Some(k), None) => format!("(masukkan API key, atau set ${k} nanti)"),
            _ => "(opsional)".to_string(),
        };
        let entered = prompt_secret(&format!("{BOLD}3. API Key{RESET} {DIM}{hint}{RESET}: "))?;
        if !entered.is_empty() {
            (Some(entered.clone()), Some(entered))
        } else if let Some(ev) = env_present {
            println!("{DIM}   → menggunakan environment variable ${}{RESET}", env_key_name.unwrap_or("API_KEY"));
            (None, Some(ev))
        } else {
            (None, None)
        }
    };

    // 4. Pilih Model (coba fetch live /models)
    println!();
    println!("{DIM}4. Memeriksa daftar model dari {base_url}…{RESET}");
    let probe = OpenAiClient::new(base_url.clone(), runtime_api_key, default_model.clone());
    let fetched = probe.fetch_models(None).await.ok().unwrap_or_default();

    let model = if !fetched.is_empty() {
        let shown: Vec<&String> = fetched.iter().take(15).collect();
        for (i, m) in shown.iter().enumerate() {
            println!("  {CYAN}{:>2}{RESET}. {m}", i + 1);
        }
        if fetched.len() > shown.len() {
            println!("  {DIM}… (+{} model lain, bisa diganti kapan saja via /model){RESET}", fetched.len() - shown.len());
        }
        let m_pick = prompt_line(&format!(
            "{YELLOW}Pilih nomor / ketik model ID (enter = {default_model}): {RESET}"
        ))?;
        if m_pick.is_empty() {
            default_model
        } else if let Ok(n) = m_pick.parse::<usize>() {
            if n >= 1 && n <= shown.len() {
                shown[n - 1].clone()
            } else {
                m_pick
            }
        } else {
            m_pick
        }
    } else {
        let m_pick = prompt_line(&format!(
            "{BOLD}4. Model ID{RESET} {DIM}(enter = {default_model}){RESET}: "
        ))?;
        if m_pick.is_empty() {
            default_model
        } else {
            m_pick
        }
    };

    let prefs = UserPreferences {
        provider: Some(provider_name.clone()),
        base_url: Some(base_url.clone()),
        api_key: saved_api_key,
        model: Some(model.clone()),
        sandbox: Some(false),
        mode: Some("auto".to_string()),
        auto_compact_pct: Some(80),
    };

    println!();
    println!(
        "{GREEN}✓ Setup selesai:{RESET} {BOLD}{provider_name}{RESET} · {CYAN}{model}{RESET} {DIM}({base_url}){RESET}"
    );
    println!("{DIM}  Ubah kapan saja lewat `agentcli --setup` atau reset total lewat `/reset`.{RESET}\n");
    Ok(prefs)
}
