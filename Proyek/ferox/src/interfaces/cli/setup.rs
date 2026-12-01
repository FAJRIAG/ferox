//! Interface CLI — Interactive First-Run Onboarding & Setup Wizard (`ferox --setup` / `--reset`).
//!
//! Muncul otomatis saat pertama kali dijalankan tanpa `~/.config/ferox/config.json` pada TTY,
//! atau kapan saja lewat `ferox --setup` / `ferox --reset`.
//!
//! Langkah 4 (pilih model) menyediakan **Interactive Scrollable & Filterable Picker** pada TTY
//! (`↑`/`↓`, `PgUp`/`PgDn`, `Home`/`End`, mouse wheel, serta ketik langsung untuk menyaring ratusan model).

use crate::domain::ports::{LlmPort, UserPreferences};
use crate::infrastructure::config::providers::PROVIDERS;
use crate::infrastructure::llm::openai_client::OpenAiClient;
use anyhow::{anyhow, Result};
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};
use ratatui::Terminal;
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

/// Baca API key dengan masking `*` + bracketed paste saat di TTY agar kunci aman dan bersih.
fn prompt_secret(label: &str) -> Result<String> {
    if !io::stdin().is_terminal() {
        return prompt_line(label);
    }
    print!("{label}");
    io::stdout().flush()?;
    enable_raw_mode()?;
    let _ = execute!(io::stdout(), EnableBracketedPaste);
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
                let clean: String = p
                    .chars()
                    .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
                    .collect();
                let clean = clean.trim();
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
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    let _ = disable_raw_mode();
    println!();
    result
}

struct PickerGuard;

impl PickerGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableBracketedPaste,
            EnableMouseCapture
        )?;
        Ok(Self)
    }
}

impl Drop for PickerGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen
        );
    }
}

/// Interactive scrollable & live-filterable model picker untuk langkah 4 Setup Wizard.
fn pick_model_interactive(
    models: &[String],
    base_url: &str,
    default_model: &str,
) -> Result<String> {
    let _guard = PickerGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut filter = String::new();
    let mut index: usize = 0;

    let accent_cyan = Color::Rgb(86, 198, 224);
    let accent_amber = Color::Rgb(236, 194, 114);
    let border_muted = Color::Rgb(64, 78, 102);
    let text_muted = Color::Rgb(126, 140, 162);
    let text_soft = Color::Rgb(196, 206, 222);
    let surface_sel = Color::Rgb(30, 50, 74);

    loop {
        // Multi-word filter (mis. "deepseek free" cocok dengan "openrouter/deepseek/deepseek-chat-free")
        let terms: Vec<String> = filter
            .split_whitespace()
            .map(|t| t.to_lowercase())
            .collect();
        let filtered: Vec<&String> = if terms.is_empty() {
            models.iter().collect()
        } else {
            models
                .iter()
                .filter(|m| {
                    let lc = m.to_lowercase();
                    terms.iter().all(|t| lc.contains(t))
                })
                .collect()
        };

        if !filtered.is_empty() && index >= filtered.len() {
            index = filtered.len() - 1;
        }

        terminal.draw(|f| {
            let area = f.area();
            if area.width < 16 || area.height < 8 {
                return;
            }
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(4),
                    Constraint::Length(2),
                ])
                .split(area);

            // 1. Kotak filter pencarian live
            let filter_block = Block::default()
                .title(Span::styled(
                    format!(" ◆ Pilih Model dari {base_url} ({} tersedia) ", models.len()),
                    Style::default().fg(accent_cyan).add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(accent_cyan))
                .padding(Padding::horizontal(1));
            let filter_line = if filter.is_empty() {
                Line::from(vec![
                    Span::styled("Filter: ", Style::default().fg(text_muted)),
                    Span::styled(
                        "ketik untuk mencari (mis. deepseek, claude, flash)…",
                        Style::default().fg(text_muted),
                    ),
                ])
            } else {
                Line::from(vec![
                    Span::styled("Filter: ", Style::default().fg(text_muted)),
                    Span::styled(filter.clone(), Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
                    Span::styled(" ", Style::default().bg(accent_cyan).fg(Color::Black)),
                ])
            };
            f.render_widget(Paragraph::new(filter_line).block(filter_block), chunks[0]);

            // 2. Daftar model yang bisa di-scroll penuh
            let visible_rows = chunks[1].height.saturating_sub(2).max(1) as usize;
            let total = filtered.len();
            let pos_label = if total == 0 {
                "0 cocok".to_string()
            } else {
                format!("{}/{total}", index + 1)
            };
            let list_block = Block::default()
                .title(Span::styled(
                    format!(" Daftar Model ({pos_label}) "),
                    Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(border_muted))
                .padding(Padding::horizontal(1));

            let mut lines: Vec<Line<'static>> = Vec::new();
            if total == 0 {
                lines.push(Line::styled(
                    format!(
                        "  Tidak ada model cocok — tekan Enter untuk memakai \"{}\" sebagai ID literal",
                        if filter.trim().is_empty() { default_model } else { filter.trim() }
                    ),
                    Style::default().fg(accent_amber),
                ));
            } else {
                let start = index
                    .saturating_sub(visible_rows / 2)
                    .min(total.saturating_sub(visible_rows));
                let end = (start + visible_rows).min(total);
                let inner_w = chunks[1].width.saturating_sub(4) as usize;
                let num_w = total.to_string().len().max(2);

                for (offset, m) in filtered[start..end].iter().enumerate() {
                    let real_idx = start + offset;
                    let selected = real_idx == index;
                    let row_bg = if selected { surface_sel } else { Color::Reset };
                    let marker = if selected { "▸ " } else { "  " };
                    let num = format!("{marker}{:>width$}. ", real_idx + 1, width = num_w);
                    let used = num.chars().count() + m.chars().count();
                    let pad = inner_w.saturating_sub(used);

                    lines.push(Line::from(vec![
                        Span::styled(
                            num,
                            Style::default()
                                .fg(if selected { accent_cyan } else { text_muted })
                                .bg(row_bg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            (*m).clone(),
                            Style::default()
                                .fg(if selected { Color::White } else { text_soft })
                                .bg(row_bg)
                                .add_modifier(if selected {
                                    Modifier::BOLD
                                } else {
                                    Modifier::empty()
                                }),
                        ),
                        Span::styled(" ".repeat(pad), Style::default().bg(row_bg)),
                    ]));
                }
            }
            f.render_widget(Paragraph::new(lines).block(list_block), chunks[1]);

            // 3. Petunjuk navigasi
            let help = Line::from(vec![
                Span::styled(" ↑/↓", Style::default().fg(accent_cyan).add_modifier(Modifier::BOLD)),
                Span::styled(" pilih · ", Style::default().fg(text_muted)),
                Span::styled("PgUp/PgDn / Wheel", Style::default().fg(text_soft)),
                Span::styled(" scroll · ", Style::default().fg(text_muted)),
                Span::styled("Ketik", Style::default().fg(text_soft)),
                Span::styled(" cari · ", Style::default().fg(text_muted)),
                Span::styled("Enter", Style::default().fg(Color::Rgb(118, 214, 146)).add_modifier(Modifier::BOLD)),
                Span::styled(" konfirmasi · ", Style::default().fg(text_muted)),
                Span::styled("Esc", Style::default().fg(accent_amber)),
                Span::styled(format!(" default ({default_model})"), Style::default().fg(text_muted)),
            ]);
            f.render_widget(Paragraph::new(help), chunks[2]);
        })?;

        match event::read()? {
            Event::Mouse(me) => match me.kind {
                MouseEventKind::ScrollUp => {
                    index = index.saturating_sub(3);
                }
                MouseEventKind::ScrollDown if !filtered.is_empty() => {
                    index = (index + 3).min(filtered.len() - 1);
                }
                _ => {}
            },
            Event::Paste(p) => {
                let clean: String = p
                    .chars()
                    .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
                    .collect();
                filter.push_str(clean.trim());
                index = 0;
            }
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                    return Err(anyhow!("setup dibatalkan (Ctrl+C)"));
                }
                match key.code {
                    KeyCode::Esc => return Ok(default_model.to_string()),
                    KeyCode::Up => {
                        if !filtered.is_empty() {
                            index = if index == 0 {
                                filtered.len() - 1
                            } else {
                                index - 1
                            };
                        }
                    }
                    KeyCode::Down => {
                        if !filtered.is_empty() {
                            index = (index + 1) % filtered.len();
                        }
                    }
                    KeyCode::PageUp => {
                        index = index.saturating_sub(10);
                    }
                    KeyCode::PageDown => {
                        if !filtered.is_empty() {
                            index = (index + 10).min(filtered.len() - 1);
                        }
                    }
                    KeyCode::Home => {
                        index = 0;
                    }
                    KeyCode::End => {
                        if !filtered.is_empty() {
                            index = filtered.len() - 1;
                        }
                    }
                    KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        index = index.saturating_sub(1);
                    }
                    KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        if !filtered.is_empty() {
                            index = (index + 1).min(filtered.len() - 1);
                        }
                    }
                    KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        filter.clear();
                        index = 0;
                    }
                    KeyCode::Backspace => {
                        filter.pop();
                        index = 0;
                    }
                    KeyCode::Enter => {
                        if !filtered.is_empty() {
                            return Ok(filtered[index.min(filtered.len() - 1)].clone());
                        }
                        let trimmed = filter.trim();
                        if !trimmed.is_empty() {
                            return Ok(trimmed.to_string());
                        }
                        return Ok(default_model.to_string());
                    }
                    KeyCode::Char(c)
                        if !key.modifiers.contains(KeyModifiers::CONTROL)
                            && !key.modifiers.contains(KeyModifiers::ALT) =>
                    {
                        filter.push(c);
                        index = 0;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

pub async fn run_setup_wizard() -> Result<UserPreferences> {
    let version = env!("CARGO_PKG_VERSION");
    let is_tty = io::stdin().is_terminal() && io::stdout().is_terminal();

    println!();
    println!("{CYAN_BOLD}◆ ferox v{version} (Fe₂O₃) — Setup Awal{RESET}");
    println!("{DIM}Konfigurasi provider, endpoint, API key, dan model aktif.{RESET}");
    println!("{DIM}Disimpan aman ke ~/.config/ferox/config.json (chmod 600).{RESET}");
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

    // 4. Pilih Model (fetch live /models → interactive scrollable picker di TTY)
    println!();
    println!("{DIM}4. Memeriksa daftar model dari {base_url}…{RESET}");
    let probe = OpenAiClient::new(base_url.clone(), runtime_api_key, default_model.clone());
    let fetched = probe.fetch_models(None).await.ok().unwrap_or_default();

    let model = if !fetched.is_empty() && is_tty {
        let chosen = pick_model_interactive(&fetched, &base_url, &default_model)?;
        println!("   {GREEN}✓{RESET} Model dipilih: {CYAN}{chosen}{RESET} {DIM}(dari {} model){RESET}", fetched.len());
        chosen
    } else if !fetched.is_empty() {
        let shown: Vec<&String> = fetched.iter().take(15).collect();
        for (i, m) in shown.iter().enumerate() {
            println!("  {CYAN}{:>2}{RESET}. {m}", i + 1);
        }
        if fetched.len() > shown.len() {
            println!("  {DIM}… (+{} model lain){RESET}", fetched.len() - shown.len());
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

    let existing_prefs = crate::interfaces::cli::container::load_user_preferences();
    let prefs = UserPreferences {
        provider: Some(provider_name.clone()),
        base_url: Some(base_url.clone()),
        api_key: saved_api_key,
        model: Some(model.clone()),
        sandbox: existing_prefs.sandbox.or(Some(false)),
        mode: existing_prefs.mode.or_else(|| Some("auto".to_string())),
        auto_compact_pct: existing_prefs.auto_compact_pct.or(Some(80)),
        max_rounds: existing_prefs.max_rounds,
    };

    println!();
    println!(
        "{GREEN}✓ Setup selesai:{RESET} {BOLD}{provider_name}{RESET} · {CYAN}{model}{RESET} {DIM}({base_url}){RESET}"
    );
    println!("{DIM}  Ubah kapan saja lewat `ferox --setup` atau reset total lewat `/reset`.{RESET}\n");
    Ok(prefs)
}
