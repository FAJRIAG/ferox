//! Interface TUI — renderer presentasional berbasis `ratatui`.
//!
//! Komponen utama:
//!   - Top status bar persisten (brand, provider/model, mode/sandbox/tools/ctx)
//!   - Welcome hero dashboard 2-kolom saat riwayat kosong (hilang otomatis saat chat mulai)
//!   - Riwayat percakapan dengan markdown highlighter ringan & tool card berwarna diff
//!   - Live ActivityPanel berbingkai (spinner, fase, ronde, timer, reasoning, run_bash stdout)
//!   - Interactive Slash Command Popup saat mengetik `/` (filter live, ↑↓, Tab, Enter, Esc)
//!   - Rounded input box dengan padding lega & posisi kursor akurat + footer keybind
//!   - Overlay modal ConfirmDialog & ModelPicker

use crate::application::slash_commands::SlashCommandSpec;
use crate::domain::conversation::message::RenderBlock;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap};
use ratatui::Frame;

const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

// Palet warna konsisten (transparan-friendly untuk terminal gelap/ber-wallpaper)
const ACCENT_CYAN: Color = Color::Rgb(86, 198, 224);
const ACCENT_BLUE: Color = Color::Rgb(110, 178, 248);
const ACCENT_PURPLE: Color = Color::Rgb(194, 134, 232);
const ACCENT_GREEN: Color = Color::Rgb(118, 214, 146);
const ACCENT_AMBER: Color = Color::Rgb(236, 194, 114);
const ACCENT_RED: Color = Color::Rgb(242, 116, 116);
const BORDER_MUTED: Color = Color::Rgb(64, 78, 102);
const TEXT_MUTED: Color = Color::Rgb(126, 140, 162);
const TEXT_SOFT: Color = Color::Rgb(196, 206, 222);
const SURFACE_SELECT: Color = Color::Rgb(30, 50, 74);
const SURFACE_CODE: Color = Color::Rgb(22, 30, 44);

#[derive(Debug, Clone, Default)]
pub struct ActivityState {
    pub phase: String,
    pub round: usize,
    pub max_rounds: usize,
    pub reasoning: String,
    pub tool_output: String,
    pub live_text: String,
}

#[derive(Debug, Clone)]
pub struct ModelPickerState {
    pub models: Vec<String>,
    pub filter: String,
    pub index: usize,
}

impl ModelPickerState {
    pub fn filtered(&self) -> Vec<&String> {
        if self.filter.is_empty() {
            self.models.iter().collect()
        } else {
            let f = self.filter.to_lowercase();
            self.models
                .iter()
                .filter(|m| m.to_lowercase().contains(&f))
                .collect()
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DashboardMeta {
    pub session_id: String,
    pub builtin_tools: usize,
    pub mcp_tools: usize,
    pub skill_count: usize,
    pub saved_sessions: usize,
    pub recent_session_preview: Option<String>,
}

pub struct SlashPopupSnapshot<'a> {
    pub query: &'a str,
    pub items: &'a [&'static SlashCommandSpec],
    pub selected: usize,
}

pub struct UiSnapshot<'a> {
    pub version: &'a str,
    pub host: &'a str,
    pub cwd: &'a str,
    pub model: &'a str,
    pub mode: &'a str,
    pub sandbox: bool,
    pub footer_usage: &'a str,
    pub meta: &'a DashboardMeta,
    pub blocks: &'a [RenderBlock],
    pub busy: bool,
    pub spinner_tick: usize,
    pub elapsed_ms: u64,
    pub activity: &'a ActivityState,
    pub confirm_question: Option<&'a str>,
    pub model_picker: Option<&'a ModelPickerState>,
    pub slash_popup: Option<SlashPopupSnapshot<'a>>,
    pub input: &'a str,
    pub cursor: usize,
    pub scroll_from_bottom: u16,
}

pub fn short_model(m: &str) -> &str {
    m.rsplit('/').next().unwrap_or(m)
}

pub fn format_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.1}s", ms as f64 / 1000.0)
    }
}

pub fn render_ui(frame: &mut Frame<'_>, state: &UiSnapshot<'_>) {
    let area = frame.area();
    if area.width < 8 || area.height < 6 {
        return;
    }

    let top_h: u16 = if area.height >= 12 { 2 } else { 0 };
    let input_h: u16 = 4;

    let activity_h: u16 = if state.busy {
        let mut h = 3u16;
        if !state.activity.reasoning.trim().is_empty() && state.activity.live_text.is_empty() {
            let lines = state.activity.reasoning.trim().lines().count().min(5) as u16;
            h += lines + 1;
        }
        if !state.activity.tool_output.trim().is_empty() {
            let lines = state.activity.tool_output.trim_end().lines().count().min(6) as u16;
            h += lines + 1;
        }
        h.min(12)
    } else {
        0
    };

    let avail_above_input = area
        .height
        .saturating_sub(top_h + input_h + activity_h + 3);
    let slash_h: u16 = if let Some(ref popup) = state.slash_popup {
        let rows = popup.items.len().clamp(1, 8) as u16;
        (rows + 2).min(avail_above_input).max(if avail_above_input >= 3 { 3 } else { 0 })
    } else {
        0
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_h),
            Constraint::Min(3),
            Constraint::Length(activity_h),
            Constraint::Length(slash_h),
            Constraint::Length(input_h),
        ])
        .split(area);

    if top_h > 0 {
        render_top_bar(frame, chunks[0], state);
    }

    if state.blocks.is_empty() && !state.busy {
        render_welcome(frame, chunks[1], state);
    } else {
        render_history(frame, chunks[1], state);
    }

    if state.busy && activity_h > 0 {
        render_activity(frame, chunks[2], state);
    }

    if let Some(ref popup) = state.slash_popup {
        if slash_h >= 3 {
            render_slash_popup(frame, chunks[3], popup);
        }
    }

    render_input_and_footer(frame, chunks[4], state);

    // Overlay modal (ConfirmDialog atau ModelPicker)
    if let Some(question) = state.confirm_question {
        render_confirm_overlay(frame, area, question);
    } else if let Some(picker) = state.model_picker {
        render_model_picker_overlay(frame, area, picker, state.model);
    }
}

fn render_top_bar(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1)])
        .split(area);

    let left = Line::from(vec![
        Span::styled(" ◆ ", Style::default().fg(ACCENT_CYAN)),
        Span::styled(
            format!("agentcli v{}", state.version),
            Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" · ", Style::default().fg(BORDER_MUTED)),
        Span::styled(state.host.to_string(), Style::default().fg(TEXT_MUTED)),
        Span::styled(" · ", Style::default().fg(BORDER_MUTED)),
        Span::styled(
            short_model(state.model).to_string(),
            Style::default().fg(ACCENT_BLUE).add_modifier(Modifier::BOLD),
        ),
    ]);

    let mut right_spans: Vec<Span<'static>> = Vec::new();
    let (mode_label, mode_color) = if state.mode == "auto" {
        ("AUTO", ACCENT_GREEN)
    } else {
        ("CONFIRM", ACCENT_AMBER)
    };
    right_spans.push(Span::styled(
        format!("[{mode_label}]"),
        Style::default().fg(mode_color).add_modifier(Modifier::BOLD),
    ));
    if state.sandbox {
        right_spans.push(Span::raw(" "));
        right_spans.push(Span::styled(
            "[SANDBOX]",
            Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
        ));
    }
    let tools_label = if state.meta.mcp_tools > 0 {
        format!(
            " · {}+{}mcp tools",
            state.meta.builtin_tools, state.meta.mcp_tools
        )
    } else {
        format!(" · {} tools", state.meta.builtin_tools)
    };
    right_spans.push(Span::styled(tools_label, Style::default().fg(TEXT_MUTED)));
    if state.meta.skill_count > 0 {
        right_spans.push(Span::styled(
            format!(" · {} skills", state.meta.skill_count),
            Style::default().fg(TEXT_MUTED),
        ));
    }
    right_spans.push(Span::styled(
        format!(" · {} ", state.footer_usage),
        Style::default().fg(TEXT_SOFT),
    ));

    let right_line = Line::from(right_spans);
    let right_w = (right_line.width() as u16 + 1).min(area.width.saturating_sub(12));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(12), Constraint::Length(right_w)])
        .split(rows[0]);

    frame.render_widget(Paragraph::new(left), cols[0]);
    frame.render_widget(
        Paragraph::new(right_line).alignment(Alignment::Right),
        cols[1],
    );

    let divider = "─".repeat(area.width as usize);
    frame.render_widget(
        Paragraph::new(Line::styled(divider, Style::default().fg(BORDER_MUTED))),
        rows[1],
    );
}

fn render_welcome(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    // Bungkus konten welcome dengan margin horizontal ringan dan diposisikan rapi
    let pad_x: u16 = if area.width >= 96 { 2 } else { 1 };
    let inner_w = area.width.saturating_sub(pad_x * 2).min(118);
    let start_x = area.x + area.width.saturating_sub(inner_w) / 2;

    let wide = inner_w >= 78 && area.height >= 15;
    let total_h: u16 = if wide { 17 } else { 14 };
    let start_y = if area.height > total_h + 2 {
        area.y + (area.height - total_h) / 3
    } else {
        area.y
    };
    let canvas = Rect::new(
        start_x,
        start_y,
        inner_w,
        area.height.saturating_sub(start_y - area.y),
    );

    let banner_h: u16 = 7.min(canvas.height);
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(banner_h), Constraint::Min(0)])
        .split(canvas);

    // 1. Hero Banner Card
    let banner_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_MUTED))
        .padding(Padding::horizontal(1));

    let short_sid: String = state.meta.session_id.chars().take(18).collect();
    let banner_lines = vec![
        Line::from(vec![
            Span::styled("  ██████  ", Style::default().fg(ACCENT_BLUE)),
            Span::raw("  "),
            Span::styled(
                "A G E N T C L I",
                Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  v{}", state.version),
                Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  Rust Native", Style::default().fg(ACCENT_AMBER)),
        ]),
        Line::from(vec![
            Span::styled(" ██    ██ ", Style::default().fg(ACCENT_PURPLE)),
            Span::raw("  "),
            Span::styled("Universal Agentic CLI", Style::default().fg(TEXT_SOFT)),
        ]),
        Line::from(vec![
            Span::styled(" ████████ ", Style::default().fg(ACCENT_GREEN)),
            Span::raw("  "),
            Span::styled("Workspace ", Style::default().fg(TEXT_MUTED)),
            Span::styled(state.cwd.to_string(), Style::default().fg(Color::White)),
        ]),
        Line::from(vec![
            Span::styled(" ██    ██ ", Style::default().fg(ACCENT_AMBER)),
            Span::raw("  "),
            Span::styled("Endpoint  ", Style::default().fg(TEXT_MUTED)),
            Span::styled(state.host.to_string(), Style::default().fg(ACCENT_BLUE)),
            Span::styled("  ·  Sesi ", Style::default().fg(TEXT_MUTED)),
            Span::styled(short_sid, Style::default().fg(TEXT_SOFT)),
        ]),
        Line::from(vec![
            Span::styled(" ██    ██ ", Style::default().fg(ACCENT_CYAN)),
            Span::raw("  "),
            Span::styled("Tips: ", Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD)),
            Span::styled("Ketik ", Style::default().fg(TEXT_MUTED)),
            Span::styled("/", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(" untuk menu perintah interaktif · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("Shift+Tab", Style::default().fg(ACCENT_GREEN)),
            Span::styled(" ganti mode", Style::default().fg(TEXT_MUTED)),
        ]),
    ];
    frame.render_widget(Paragraph::new(banner_lines).block(banner_block), sections[0]);

    // 2. Two-column Info Cards (Status Lingkungan + Mulai Cepat)
    if sections[1].height >= 7 && wide {
        let card_h = sections[1].height.min(11);
        let cards_area = Rect::new(sections[1].x, sections[1].y, sections[1].width, card_h);
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(48), Constraint::Length(1), Constraint::Percentage(52)])
            .split(cards_area);

        // Kiri: Status Lingkungan
        let status_block = Block::default()
            .title(Span::styled(
                " ● Status Lingkungan ",
                Style::default().fg(ACCENT_GREEN).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(BORDER_MUTED))
            .padding(Padding::horizontal(1));

        let (mode_txt, mode_col) = if state.mode == "auto" {
            ("auto (edit & bash aman otomatis)", ACCENT_GREEN)
        } else {
            ("confirm (minta izin y/n)", ACCENT_AMBER)
        };
        let (sb_txt, sb_col) = if state.sandbox {
            ("AKTIF (Seatbelt / bwrap)", ACCENT_CYAN)
        } else {
            ("MATI  (/sandbox on untuk aktifkan)", TEXT_MUTED)
        };
        let tools_txt = if state.meta.mcp_tools > 0 {
            format!(
                "{} built-in + {} MCP aktif",
                state.meta.builtin_tools, state.meta.mcp_tools
            )
        } else {
            format!("{} built-in (read/edit/bash/web/skill)", state.meta.builtin_tools)
        };
        let sessions_txt = match &state.meta.recent_session_preview {
            Some(prev) if state.meta.saved_sessions > 0 => {
                let clip: String = prev.chars().take(24).collect();
                format!("{} tersimpan · \"{}\"", state.meta.saved_sessions, clip)
            }
            _ => format!("{} tersimpan", state.meta.saved_sessions),
        };

        let status_lines = vec![
            kv_line("Model", short_model(state.model), ACCENT_BLUE),
            kv_line("Mode", mode_txt, mode_col),
            kv_line("Sandbox", sb_txt, sb_col),
            kv_line("Tools", &tools_txt, TEXT_SOFT),
            kv_line(
                "Skills",
                &format!("{} skill siap dimuat (/skills)", state.meta.skill_count),
                if state.meta.skill_count > 0 { ACCENT_PURPLE } else { TEXT_MUTED },
            ),
            kv_line("Riwayat", &sessions_txt, TEXT_SOFT),
            kv_line("Konteks", state.footer_usage, ACCENT_AMBER),
        ];
        frame.render_widget(
            Paragraph::new(status_lines)
                .wrap(Wrap { trim: true })
                .block(status_block),
            cols[0],
        );

        // Kanan: Mulai Cepat (Perintah Slash)
        let quick_block = Block::default()
            .title(Span::styled(
                " ◆ Mulai Cepat (ketik /) ",
                Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(BORDER_MUTED))
            .padding(Padding::horizontal(1));

        let quick_rows = [
            ("/model", "Pilih / ganti model LLM (picker)"),
            ("/resume", "Lanjutkan sesi percakapan sebelumnya"),
            ("/skills", "Lihat daftar skill & muat panduan"),
            ("/mcp", "Cek server MCP & tool eksternal"),
            ("/sandbox", "Aktif/matikan sandbox OS run_bash"),
            ("/undo", "Kembalikan file ke checkpoint"),
            ("/stats", "Statistik token & estimasi biaya"),
            ("/help", "Tampilkan seluruh perintah & shortcut"),
        ];
        let quick_lines: Vec<Line<'static>> = quick_rows
            .iter()
            .map(|(cmd, desc)| {
                Line::from(vec![
                    Span::styled(
                        format!("{cmd:<10}"),
                        Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled((*desc).to_string(), Style::default().fg(TEXT_SOFT)),
                ])
            })
            .collect();
        frame.render_widget(
            Paragraph::new(quick_lines)
                .wrap(Wrap { trim: true })
                .block(quick_block),
            cols[2],
        );
    } else if sections[1].height >= 3 && state.slash_popup.is_none() {
        // Fallback kompak untuk terminal sempit (sembunyikan saat popup `/` sudah terbuka)
        let compact_area = Rect::new(sections[1].x, sections[1].y, sections[1].width, 3);
        let compact_block = Block::default()
            .title(Span::styled(
                " ◆ Ketik / untuk Menu Perintah ",
                Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(BORDER_MUTED))
            .padding(Padding::horizontal(1));
        let lines = vec![
            Line::from(vec![
                Span::styled("/model ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
                Span::styled("ganti model · ", Style::default().fg(TEXT_MUTED)),
                Span::styled("/resume ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
                Span::styled("sesi · ", Style::default().fg(TEXT_MUTED)),
                Span::styled("/undo ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
                Span::styled("pulihkan · ", Style::default().fg(TEXT_MUTED)),
                Span::styled("/help ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
                Span::styled("bantuan", Style::default().fg(TEXT_MUTED)),
            ]),
        ];
        frame.render_widget(Paragraph::new(lines).block(compact_block), compact_area);
    }
}

fn kv_line(key: &str, val: &str, val_color: Color) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{key:<9}"), Style::default().fg(TEXT_MUTED)),
        Span::styled(val.to_string(), Style::default().fg(val_color)),
    ])
}

fn render_history(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::raw(""));

    for block in state.blocks {
        match block {
            RenderBlock::User { text } => {
                for (i, l) in text.lines().enumerate() {
                    if i == 0 {
                        lines.push(Line::from(vec![
                            Span::styled(" ┃ ", Style::default().fg(ACCENT_BLUE)),
                            Span::styled(
                                "❯ ",
                                Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                l.to_string(),
                                Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                            ),
                        ]));
                    } else {
                        lines.push(Line::from(vec![
                            Span::styled(" ┃ ", Style::default().fg(ACCENT_BLUE)),
                            Span::raw("  "),
                            Span::styled(l.to_string(), Style::default().fg(Color::White)),
                        ]));
                    }
                }
                lines.push(Line::raw(""));
            }
            RenderBlock::Assistant { text } => {
                push_markdown_lines(&mut lines, text, false);
                lines.push(Line::raw(""));
            }
            RenderBlock::Tool {
                name,
                summary,
                result,
                error,
                duration_ms,
            } => {
                let (icon, color) = if *error {
                    ("✗", ACCENT_RED)
                } else {
                    ("⚙", ACCENT_AMBER)
                };
                let dur = duration_ms
                    .map(|ms| format!(" ({})", format_duration(ms)))
                    .unwrap_or_default();
                lines.push(Line::from(vec![
                    Span::styled("  ╭─ ", Style::default().fg(BORDER_MUTED)),
                    Span::styled(
                        format!("{icon} {name}"),
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!(" {summary}"), Style::default().fg(TEXT_SOFT)),
                    Span::styled(dur, Style::default().fg(TEXT_MUTED)),
                ]));
                for l in result.lines().take(10) {
                    let line_color = if l.starts_with('+') && !l.starts_with("+++") {
                        ACCENT_GREEN
                    } else if l.starts_with('-') && !l.starts_with("---") {
                        ACCENT_RED
                    } else if l.starts_with("@@") {
                        ACCENT_CYAN
                    } else {
                        TEXT_MUTED
                    };
                    lines.push(Line::from(vec![
                        Span::styled("  │ ", Style::default().fg(BORDER_MUTED)),
                        Span::styled(l.to_string(), Style::default().fg(line_color)),
                    ]));
                }
                let total_result_lines = result.lines().count();
                if total_result_lines > 10 {
                    lines.push(Line::from(vec![
                        Span::styled("  │ ", Style::default().fg(BORDER_MUTED)),
                        Span::styled(
                            format!("… (+{} baris lagi)", total_result_lines - 10),
                            Style::default().fg(TEXT_MUTED).add_modifier(Modifier::ITALIC),
                        ),
                    ]));
                }
                lines.push(Line::styled("  ╰─", Style::default().fg(BORDER_MUTED)));
                lines.push(Line::raw(""));
            }
        }
    }

    // Streaming live jawaban di bagian bawah riwayat
    if state.busy && !state.activity.live_text.is_empty() {
        push_markdown_lines(&mut lines, &state.activity.live_text, true);
        lines.push(Line::raw(""));
    }

    let width = area.width.max(1) as usize;
    let total_visual_lines: usize = lines
        .iter()
        .map(|l| {
            let w = l.width();
            if w == 0 {
                1
            } else {
                w.div_ceil(width)
            }
        })
        .sum();
    let view_h = area.height as usize;
    let max_scroll = total_visual_lines.saturating_sub(view_h) as u16;
    let scroll_y = max_scroll.saturating_sub(state.scroll_from_bottom);

    let para = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll_y, 0));
    frame.render_widget(para, area);
}

fn push_markdown_lines(out: &mut Vec<Line<'static>>, text: &str, streaming_cursor: bool) {
    let raw_lines: Vec<&str> = if text.is_empty() {
        vec![""]
    } else {
        text.lines().collect()
    };
    let last_idx = raw_lines.len().saturating_sub(1);
    let mut in_code = false;

    for (i, line) in raw_lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            in_code = !in_code;
            if in_code {
                let lang = rest.trim();
                let header = if lang.is_empty() {
                    "┌─ code ────────────────────────".to_string()
                } else {
                    format!("┌─ {lang} ────────────────────────")
                };
                out.push(Line::from(vec![
                    Span::styled(" ┃ ", Style::default().fg(ACCENT_GREEN)),
                    Span::styled(header, Style::default().fg(BORDER_MUTED)),
                ]));
            } else {
                out.push(Line::from(vec![
                    Span::styled(" ┃ ", Style::default().fg(ACCENT_GREEN)),
                    Span::styled("└───────────────────────────────", Style::default().fg(BORDER_MUTED)),
                ]));
            }
            continue;
        }

        let mut spans: Vec<Span<'static>> = vec![Span::styled(" ┃ ", Style::default().fg(ACCENT_GREEN))];
        if in_code {
            spans.push(Span::styled("│ ", Style::default().fg(BORDER_MUTED)));
            spans.push(Span::styled(
                (*line).to_string(),
                Style::default().fg(Color::Rgb(214, 228, 248)).bg(SURFACE_CODE),
            ));
        } else if let Some(h) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            spans.push(Span::styled(
                h.to_string(),
                Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD),
            ));
        } else if let Some(bullet) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let indent_len = line.len() - trimmed.len();
            if indent_len > 0 {
                spans.push(Span::raw(" ".repeat(indent_len)));
            }
            spans.push(Span::styled("• ", Style::default().fg(ACCENT_CYAN)));
            spans.extend(parse_inline_spans(bullet));
        } else {
            spans.extend(parse_inline_spans(line));
        }

        if streaming_cursor && i == last_idx {
            spans.push(Span::styled("▋", Style::default().fg(ACCENT_CYAN)));
        }
        out.push(Line::from(spans));
    }
}

/// Parser inline markdown sederhana untuk `code` dan **bold** tanpa alokasi berat.
fn parse_inline_spans(s: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut buf = String::new();
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '`') {
                if !buf.is_empty() {
                    spans.push(Span::raw(std::mem::take(&mut buf)));
                }
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                spans.push(Span::styled(
                    format!(" {code} "),
                    Style::default().fg(ACCENT_AMBER).bg(SURFACE_CODE),
                ));
                i += end + 2;
                continue;
            }
        }
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            let mut close = None;
            let mut j = i + 2;
            while j + 1 < chars.len() {
                if chars[j] == '*' && chars[j + 1] == '*' {
                    close = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(end) = close {
                if !buf.is_empty() {
                    spans.push(Span::raw(std::mem::take(&mut buf)));
                }
                let bold_text: String = chars[i + 2..end].iter().collect();
                spans.push(Span::styled(
                    bold_text,
                    Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                ));
                i = end + 2;
                continue;
            }
        }
        buf.push(chars[i]);
        i += 1;
    }

    if !buf.is_empty() {
        spans.push(Span::raw(buf));
    }
    if spans.is_empty() {
        spans.push(Span::raw(String::new()));
    }
    spans
}

fn render_activity(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    let spin = SPINNER_FRAMES[state.spinner_tick % SPINNER_FRAMES.len()];
    let phase = if state.activity.phase.is_empty() {
        "Memproses…"
    } else {
        &state.activity.phase
    };
    let round_str = if state.activity.round > 0 {
        format!(" · ronde {}/{}", state.activity.round, state.activity.max_rounds)
    } else {
        String::new()
    };
    let time_str = if state.elapsed_ms > 0 {
        format!(" · {}", format_duration(state.elapsed_ms))
    } else {
        String::new()
    };

    let title = Line::from(vec![
        Span::styled(format!(" {spin} "), Style::default().fg(ACCENT_CYAN)),
        Span::styled(
            phase.to_string(),
            Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("{round_str}{time_str} "), Style::default().fg(TEXT_MUTED)),
    ]);

    let block = Block::default()
        .title(title)
        .title_bottom(
            Line::styled(" Esc hentikan proses ", Style::default().fg(TEXT_MUTED))
                .alignment(Alignment::Right),
        )
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT_CYAN))
        .padding(Padding::horizontal(1));

    let mut lines: Vec<Line<'static>> = Vec::new();

    if !state.activity.reasoning.trim().is_empty() && state.activity.live_text.is_empty() {
        let tail: Vec<&str> = state.activity.reasoning.trim().lines().rev().take(5).collect();
        for (i, l) in tail.into_iter().rev().enumerate() {
            let prefix = if i == 0 { "💭 " } else { "   " };
            lines.push(Line::styled(
                format!("{prefix}{l}"),
                Style::default()
                    .fg(ACCENT_PURPLE)
                    .add_modifier(Modifier::ITALIC),
            ));
        }
    }

    if !state.activity.tool_output.trim().is_empty() {
        let tail: Vec<&str> = state
            .activity
            .tool_output
            .trim_end()
            .lines()
            .rev()
            .take(6)
            .collect();
        for l in tail.into_iter().rev() {
            lines.push(Line::from(vec![
                Span::styled("│ ", Style::default().fg(BORDER_MUTED)),
                Span::styled(l.to_string(), Style::default().fg(TEXT_SOFT)),
            ]));
        }
    }

    if lines.is_empty() {
        lines.push(Line::styled(
            "Menunggu respons streaming dari provider…",
            Style::default().fg(TEXT_MUTED),
        ));
    }

    let para = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block);
    frame.render_widget(para, area);
}

fn render_slash_popup(frame: &mut Frame<'_>, area: Rect, popup: &SlashPopupSnapshot<'_>) {
    frame.render_widget(Clear, area);

    let max_rows = area.height.saturating_sub(2) as usize;
    let total = popup.items.len();
    let idx = popup.selected.min(total.saturating_sub(1));

    let counter = if total == 0 {
        "0 cocok".to_string()
    } else {
        format!("{}/{}", idx + 1, total)
    };

    let title_top = Line::from(vec![
        Span::styled(
            " / Perintah ",
            Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("({counter}) "), Style::default().fg(TEXT_MUTED)),
    ]);
    let title_bottom = Line::from(vec![Span::styled(
        " ↑↓ pilih · Tab lengkapi · Enter jalankan · Esc tutup ",
        Style::default().fg(TEXT_MUTED),
    )]);

    let block = Block::default()
        .title(title_top)
        .title_bottom(title_bottom)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT_CYAN))
        .padding(Padding::horizontal(1));

    let mut lines: Vec<Line<'static>> = Vec::new();
    if total == 0 {
        lines.push(Line::from(vec![
            Span::styled("  Tidak ada perintah yang cocok dengan ", Style::default().fg(TEXT_MUTED)),
            Span::styled(
                format!("\"{}\"", popup.query),
                Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" — tekan Esc untuk menutup", Style::default().fg(TEXT_MUTED)),
        ]));
    } else {
        let visible_n = max_rows.max(1);
        let start = idx
            .saturating_sub(visible_n / 2)
            .min(total.saturating_sub(visible_n));
        let end = (start + visible_n).min(total);
        let inner_w = area.width.saturating_sub(4) as usize;

        for (offset, spec) in popup.items[start..end].iter().enumerate() {
            let real_idx = start + offset;
            let selected = real_idx == idx;
            let row_bg = if selected { SURFACE_SELECT } else { Color::Reset };

            let marker = if selected { "▸ " } else { "  " };
            let cmd_col = format!("{:<13}", spec.name);
            let args_col = format!("{:<10}", spec.args);
            let cat_col = format!("[{}]", spec.category);

            // Hitung ruang deskripsi agar kategori sejajar rapi di kanan
            let used = 2 + 13 + 10 + cat_col.len() + 2;
            let desc_max = inner_w.saturating_sub(used);
            let desc_text = if desc_max > 3 {
                truncate_chars(spec.description, desc_max)
            } else {
                String::new()
            };
            let pad_gap = inner_w.saturating_sub(2 + 13 + 10 + desc_text.chars().count() + cat_col.len());

            let mut spans = vec![
                Span::styled(
                    marker.to_string(),
                    Style::default()
                        .fg(ACCENT_CYAN)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    cmd_col,
                    Style::default()
                        .fg(if selected { Color::White } else { ACCENT_CYAN })
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    args_col,
                    Style::default()
                        .fg(if selected { ACCENT_AMBER } else { TEXT_MUTED })
                        .bg(row_bg),
                ),
                Span::styled(
                    desc_text,
                    Style::default()
                        .fg(if selected { Color::White } else { TEXT_SOFT })
                        .bg(row_bg),
                ),
            ];
            if pad_gap > 0 {
                spans.push(Span::styled(" ".repeat(pad_gap), Style::default().bg(row_bg)));
            }
            if inner_w >= 46 {
                spans.push(Span::styled(
                    cat_col,
                    Style::default()
                        .fg(if selected { ACCENT_BLUE } else { BORDER_MUTED })
                        .bg(row_bg),
                ));
            }
            lines.push(Line::from(spans));
        }
    }

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn render_input_and_footer(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Length(1)])
        .split(area);

    let border_color = if state.busy {
        BORDER_MUTED
    } else if state.slash_popup.is_some() {
        ACCENT_CYAN
    } else {
        ACCENT_BLUE
    };

    let mode_color = if state.mode == "auto" {
        ACCENT_GREEN
    } else {
        ACCENT_AMBER
    };

    let top_left = if state.busy {
        Line::from(vec![Span::styled(
            " ● Agent sedang bekerja… (Esc hentikan · /quit atau Ctrl+C keluar) ",
            Style::default().fg(ACCENT_AMBER),
        )])
    } else if state.slash_popup.is_some() {
        Line::from(vec![Span::styled(
            " / Mode Perintah ",
            Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
        )])
    } else {
        Line::from(vec![
            Span::styled(" ❯ ", Style::default().fg(ACCENT_CYAN)),
            Span::styled("Pesan", Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            Span::styled(" · ketik ", Style::default().fg(TEXT_MUTED)),
            Span::styled("/", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(" untuk perintah ", Style::default().fg(TEXT_MUTED)),
        ])
    };

    let mut top_right_spans = vec![Span::styled(
        format!(" {} ", state.mode),
        Style::default().fg(mode_color).add_modifier(Modifier::BOLD),
    )];
    if state.sandbox {
        top_right_spans.push(Span::styled("· sandbox ", Style::default().fg(ACCENT_CYAN)));
    }

    let input_block = Block::default()
        .title(top_left)
        .title(Line::from(top_right_spans).alignment(Alignment::Right))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::horizontal(1));

    let input_line = if !state.input.is_empty() {
        let chars: Vec<char> = state.input.chars().collect();
        let cur = state.cursor.min(chars.len());
        let before: String = chars[..cur].iter().collect();
        let at_cur: String = if cur < chars.len() {
            chars[cur].to_string()
        } else {
            " ".to_string()
        };
        let after: String = if cur < chars.len() {
            chars[cur + 1..].iter().collect()
        } else {
            String::new()
        };
        let mut spans = vec![
            Span::styled("❯ ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(before, Style::default().fg(Color::White)),
            Span::styled(at_cur, Style::default().bg(ACCENT_CYAN).fg(Color::Black)),
        ];
        if !after.is_empty() {
            spans.push(Span::styled(after, Style::default().fg(Color::White)));
        }
        Line::from(spans)
    } else {
        let placeholder = if state.confirm_question.is_some() || state.model_picker.is_some() {
            "pilih opsi pada dialog di atas…"
        } else {
            "Ketik pesan atau / untuk daftar perintah…"
        };
        Line::from(vec![
            Span::styled("❯ ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(placeholder, Style::default().fg(TEXT_MUTED)),
        ])
    };
    frame.render_widget(Paragraph::new(input_line).block(input_block), rows[0]);

    // Footer kiri & kanan (lebar dinamis agar tidak saling menimpa pada model panjang)
    let left = Line::from(vec![
        Span::styled(" /", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" perintah · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("Shift+Tab", Style::default().fg(TEXT_SOFT)),
        Span::styled(" mode · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("PgUp/PgDn", Style::default().fg(TEXT_SOFT)),
        Span::styled(" scroll · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("Ctrl+C", Style::default().fg(TEXT_SOFT)),
        Span::styled(" keluar", Style::default().fg(TEXT_MUTED)),
    ]);

    let mut right_spans = vec![Span::styled(
        state.mode.to_string(),
        Style::default().fg(mode_color),
    )];
    if state.sandbox {
        right_spans.push(Span::styled(" · sandbox", Style::default().fg(ACCENT_CYAN)));
    }
    right_spans.push(Span::styled(
        format!(" · {} · {} ", short_model(state.model), state.footer_usage),
        Style::default().fg(TEXT_MUTED),
    ));
    let right_line = Line::from(right_spans);
    let right_w = (right_line.width() as u16 + 1).min(area.width.saturating_sub(14));
    let footer_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(14), Constraint::Length(right_w)])
        .split(rows[1]);

    frame.render_widget(Paragraph::new(left), footer_cols[0]);
    frame.render_widget(
        Paragraph::new(right_line).alignment(Alignment::Right),
        footer_cols[1],
    );
}

fn centered_rect(percent_x: u16, height: u16, area: Rect) -> Rect {
    let h = height.min(area.height.saturating_sub(2)).max(3);
    let y = area.y + area.height.saturating_sub(h) / 2;
    let w = (area.width * percent_x / 100).max(34).min(area.width);
    let x = area.x + area.width.saturating_sub(w) / 2;
    Rect::new(x, y, w, h)
}

fn render_confirm_overlay(frame: &mut Frame<'_>, area: Rect, question: &str) {
    let q_lines = question.lines().count().min(14) as u16;
    let rect = centered_rect(84, q_lines + 5, area);
    frame.render_widget(Clear, rect);
    let mut lines: Vec<Line<'static>> = question
        .lines()
        .take(14)
        .map(|l| {
            let color = if l.starts_with('+') && !l.starts_with("+++") {
                ACCENT_GREEN
            } else if l.starts_with('-') && !l.starts_with("---") {
                ACCENT_RED
            } else {
                Color::White
            };
            Line::styled(l.to_string(), Style::default().fg(color))
        })
        .collect();
    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        Span::styled(
            " y / Enter ",
            Style::default().bg(ACCENT_GREEN).fg(Color::Black).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" lanjutkan   ", Style::default().fg(TEXT_SOFT)),
        Span::styled(
            " n / Esc ",
            Style::default().bg(ACCENT_RED).fg(Color::Black).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" batalkan", Style::default().fg(TEXT_SOFT)),
    ]));
    let block = Block::default()
        .title(Span::styled(
            " ⚠ Konfirmasi Eksekusi ",
            Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT_AMBER))
        .padding(Padding::horizontal(1));
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }).block(block),
        rect,
    );
}

fn render_model_picker_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    picker: &ModelPickerState,
    active_model: &str,
) {
    const MAX_VISIBLE: usize = 10;
    let filtered = picker.filtered();
    let idx = picker.index.min(filtered.len().saturating_sub(1));
    let start = idx
        .saturating_sub(MAX_VISIBLE / 2)
        .min(filtered.len().saturating_sub(MAX_VISIBLE));
    let visible = &filtered[start..(start + MAX_VISIBLE).min(filtered.len())];

    let rect = centered_rect(82, (visible.len() as u16).max(2) + 6, area);
    frame.render_widget(Clear, rect);

    let mut lines = vec![
        Line::from(vec![
            Span::styled("Filter: ", Style::default().fg(TEXT_MUTED)),
            Span::styled(
                if picker.filter.is_empty() {
                    "(ketik nama model atau nomor)".to_string()
                } else {
                    picker.filter.clone()
                },
                Style::default().fg(if picker.filter.is_empty() {
                    TEXT_MUTED
                } else {
                    Color::White
                }),
            ),
        ]),
        Line::raw(""),
    ];

    if visible.is_empty() {
        lines.push(Line::styled(
            format!(
                "  Tidak ada yang cocok — Enter untuk memakai \"{}\" sebagai ID literal",
                picker.filter
            ),
            Style::default().fg(ACCENT_AMBER),
        ));
    } else {
        for (i, m) in visible.iter().enumerate() {
            let real_idx = start + i;
            let selected = real_idx == idx;
            let row_bg = if selected { SURFACE_SELECT } else { Color::Reset };
            let marker = if selected { "▸ " } else { "  " };
            let active_badge = if m.as_str() == active_model {
                "  ★ aktif"
            } else {
                ""
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{marker}{:>2}. ", real_idx + 1),
                    Style::default()
                        .fg(if selected { ACCENT_CYAN } else { TEXT_MUTED })
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    (*m).clone(),
                    Style::default()
                        .fg(if selected { Color::White } else { TEXT_SOFT })
                        .bg(row_bg)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(
                    active_badge.to_string(),
                    Style::default().fg(ACCENT_GREEN).bg(row_bg),
                ),
            ]));
        }
    }

    lines.push(Line::raw(""));
    lines.push(Line::styled(
        format!(
            "↑/↓ geser · Enter pilih · Esc batal ({} model)",
            filtered.len()
        ),
        Style::default().fg(TEXT_MUTED),
    ));

    let title = format!(" ◆ Pilih Model (aktif: {}) ", short_model(active_model));
    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT_CYAN))
        .padding(Padding::horizontal(1));
    frame.render_widget(Paragraph::new(lines).block(block), rect);
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i + 1 >= max_chars && s.chars().count() > max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}
