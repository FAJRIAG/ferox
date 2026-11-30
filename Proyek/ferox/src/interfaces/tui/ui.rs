//! Interface TUI — renderer presentasional berbasis `ratatui`.
//!
//! Komponen utama:
//!   - Top status bar persisten dengan context-window pressure gauge (hijau/kuning/merah)
//!   - Welcome hero dashboard 2-kolom saat riwayat kosong
//!   - Riwayat percakapan dengan markdown + syntax highlighting blok kode & tool card berwarna diff
//!   - Live ActivityPanel berbingkai (spinner, fase, ronde, timer, reasoning, run_bash stdout)
//!   - Popup autocomplete `/` (Slash Commands) dan `@` (Workspace Files patuh `.gitignore`)
//!   - Input box multi-baris dinamis (Shift+Enter / bracketed paste) dengan kursor akurat
//!   - Overlay modal ConfirmDialog & Unified Interactive Picker (`/model`, `/resume`, `/undo`, `/skills`)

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Model,
    Resume,
    Undo,
    Skill,
    SkillInstall,
}

#[derive(Debug, Clone)]
pub struct PickerItem {
    pub id: String,
    pub primary: String,
    pub secondary: String,
    pub badge: String,
}

#[derive(Debug, Clone)]
pub struct ListPickerState {
    pub kind: PickerKind,
    pub title: String,
    pub allow_literal: bool,
    pub items: Vec<PickerItem>,
    pub filter: String,
    pub index: usize,
}

impl ListPickerState {
    pub fn filtered(&self) -> Vec<PickerItem> {
        let terms: Vec<String> = self
            .filter
            .split_whitespace()
            .map(|t| t.to_lowercase())
            .collect();
        let mut out: Vec<PickerItem> = if terms.is_empty() {
            self.items.clone()
        } else {
            self.items
                .iter()
                .filter(|it| {
                    let hay = format!(
                        "{} {} {}",
                        it.primary.to_lowercase(),
                        it.secondary.to_lowercase(),
                        it.id.to_lowercase()
                    );
                    terms.iter().all(|t| hay.contains(t))
                })
                .cloned()
                .collect()
        };

        // Pada `/skills`, setiap ketikan pencarian juga menyediakan tombol langsung ke `skills.sh`
        let trimmed = self.filter.trim();
        if self.kind == PickerKind::Skill && !trimmed.is_empty() {
            out.push(PickerItem {
                id: format!("__skills_sh_find__:{trimmed}"),
                primary: format!("Cari & install \"{trimmed}\" di skills.sh"),
                secondary: "Tekan Enter untuk mencari online di skills.sh & langsung aktifkan"
                    .to_string(),
                badge: "[skills.sh]".to_string(),
            });
        }
        out
    }
}

#[derive(Debug, Clone, Default)]
pub struct DashboardMeta {
    pub session_id: String,
    pub builtin_tools: usize,
    pub mcp_tools: usize,
    pub skill_count: usize,
    pub active_skill_count: usize,
    pub saved_sessions: usize,
    pub recent_session_preview: Option<String>,
    pub perm_rules_count: usize,
    pub ctx_label: String,
    pub ctx_pct: u8,
}

pub struct SlashPopupSnapshot<'a> {
    pub query: &'a str,
    pub items: &'a [&'static SlashCommandSpec],
    pub selected: usize,
}

pub struct FilePopupSnapshot<'a> {
    pub query: &'a str,
    pub items: &'a [String],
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
    pub list_picker: Option<&'a ListPickerState>,
    pub slash_popup: Option<SlashPopupSnapshot<'a>>,
    pub file_popup: Option<FilePopupSnapshot<'a>>,
    pub input: &'a str,
    pub cursor: usize,
    pub scroll_from_bottom: u16,
    pub update_available: Option<&'a str>,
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

    // Tinggi dinamis kotak input multi-baris (1..=6 baris teks + 2 border + 1 footer)
    let input_line_count = state.input.split('\n').count().clamp(1, 6) as u16;
    let input_box_h = input_line_count + 2;
    let input_h = (input_box_h + 1).min(area.height.saturating_sub(top_h + 3).max(4));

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
    let popup_h: u16 = if let Some(ref popup) = state.slash_popup {
        let rows = popup.items.len().clamp(1, 8) as u16;
        (rows + 2)
            .min(avail_above_input)
            .max(if avail_above_input >= 3 { 3 } else { 0 })
    } else if let Some(ref fpop) = state.file_popup {
        let rows = fpop.items.len().clamp(1, 8) as u16;
        (rows + 2)
            .min(avail_above_input)
            .max(if avail_above_input >= 3 { 3 } else { 0 })
    } else {
        0
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_h),
            Constraint::Min(3),
            Constraint::Length(activity_h),
            Constraint::Length(popup_h),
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

    if popup_h >= 3 {
        if let Some(ref popup) = state.slash_popup {
            render_slash_popup(frame, chunks[3], popup);
        } else if let Some(ref fpop) = state.file_popup {
            render_file_popup(frame, chunks[3], fpop);
        }
    }

    render_input_and_footer(frame, chunks[4], state);

    // Overlay modal (ConfirmDialog atau Unified ListPicker)
    if let Some(question) = state.confirm_question {
        render_confirm_overlay(frame, area, question);
    } else if let Some(picker) = state.list_picker {
        render_list_picker_overlay(frame, area, picker);
    }
}

fn render_top_bar(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1)])
        .split(area);

    let left = Line::from(vec![
        Span::styled(" ◆ ", Style::default().fg(ACCENT_RED)),
        Span::styled(
            format!("ferox v{}", state.version),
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
    if let Some(ver) = state.update_available {
        right_spans.push(Span::styled(
            format!("[⬆ v{ver} · /update] "),
            Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD),
        ));
    }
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
        if state.meta.active_skill_count > 0 {
            right_spans.push(Span::styled(
                format!(" ({}★)", state.meta.active_skill_count),
                Style::default().fg(ACCENT_GREEN).add_modifier(Modifier::BOLD),
            ));
        }
    }
    let ctx_color = if state.meta.ctx_pct >= 80 {
        ACCENT_RED
    } else if state.meta.ctx_pct >= 60 {
        ACCENT_AMBER
    } else {
        TEXT_SOFT
    };
    let ctx_text = if state.meta.ctx_label.is_empty() {
        format!(" · {} ", state.footer_usage)
    } else {
        format!(" · {} ", state.meta.ctx_label)
    };
    right_spans.push(Span::styled(ctx_text, Style::default().fg(ctx_color)));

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
    let pad_x: u16 = if area.width >= 96 { 2 } else { 1 };
    let inner_w = area.width.saturating_sub(pad_x * 2).min(118);
    let start_x = area.x + area.width.saturating_sub(inner_w) / 2;

    let any_popup = state.slash_popup.is_some() || state.file_popup.is_some();
    let wide = inner_w >= 78 && area.height >= 15 && !any_popup;
    let total_h: u16 = if wide { 17 } else { 10 };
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

    let banner_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_MUTED))
        .padding(Padding::horizontal(1));

    let short_sid: String = state.meta.session_id.chars().take(18).collect();
    let banner_lines = vec![
        Line::from(vec![
            Span::styled(" ████████ ", Style::default().fg(ACCENT_RED)),
            Span::raw("  "),
            Span::styled(
                "F E R O X",
                Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  v{}", state.version),
                Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  Fe₂O₃ · Rust Native", Style::default().fg(ACCENT_RED)),
            if let Some(ver) = state.update_available {
                Span::styled(
                    format!("  ·  ⬆ Update v{ver} tersedia (/update)"),
                    Style::default().fg(ACCENT_GREEN).add_modifier(Modifier::BOLD),
                )
            } else {
                Span::raw("")
            },
        ]),
        Line::from(vec![
            Span::styled(" ██       ", Style::default().fg(Color::Rgb(240, 134, 86))),
            Span::raw("  "),
            Span::styled("Universal Agentic CLI", Style::default().fg(TEXT_SOFT)),
        ]),
        Line::from(vec![
            Span::styled(" ██████   ", Style::default().fg(ACCENT_AMBER)),
            Span::raw("  "),
            Span::styled("Workspace ", Style::default().fg(TEXT_MUTED)),
            Span::styled(state.cwd.to_string(), Style::default().fg(Color::White)),
        ]),
        Line::from(vec![
            Span::styled(" ██       ", Style::default().fg(Color::Rgb(198, 174, 126))),
            Span::raw("  "),
            Span::styled("Endpoint  ", Style::default().fg(TEXT_MUTED)),
            Span::styled(state.host.to_string(), Style::default().fg(ACCENT_BLUE)),
            Span::styled("  ·  Sesi ", Style::default().fg(TEXT_MUTED)),
            Span::styled(short_sid, Style::default().fg(TEXT_SOFT)),
        ]),
        Line::from(vec![
            Span::styled(" ██       ", Style::default().fg(ACCENT_CYAN)),
            Span::raw("  "),
            Span::styled("Tips: ", Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD)),
            Span::styled("/", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(" perintah · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("@", Style::default().fg(ACCENT_PURPLE).add_modifier(Modifier::BOLD)),
            Span::styled(" sisipkan file · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("Shift+Enter", Style::default().fg(ACCENT_GREEN)),
            Span::styled(" baris baru · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("↑↓", Style::default().fg(TEXT_SOFT)),
            Span::styled(" riwayat", Style::default().fg(TEXT_MUTED)),
        ]),
    ];
    frame.render_widget(Paragraph::new(banner_lines).block(banner_block), sections[0]);

    if sections[1].height >= 7 && wide {
        let card_h = sections[1].height.min(11);
        let cards_area = Rect::new(sections[1].x, sections[1].y, sections[1].width, card_h);
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(48),
                Constraint::Length(1),
                Constraint::Percentage(52),
            ])
            .split(cards_area);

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
            format!("{} built-in (fs/bash/web/skill/subagent)", state.meta.builtin_tools)
        };
        let sessions_txt = match &state.meta.recent_session_preview {
            Some(prev) if state.meta.saved_sessions > 0 => {
                let clip: String = prev.chars().take(24).collect();
                format!("{} tersimpan · \"{}\"", state.meta.saved_sessions, clip)
            }
            _ => format!("{} tersimpan", state.meta.saved_sessions),
        };
        let perms_txt = if state.meta.perm_rules_count > 0 {
            format!("{} aturan aktif (/config)", state.meta.perm_rules_count)
        } else {
            "default aman (/config)".to_string()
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
            kv_line("Izin", &perms_txt, TEXT_SOFT),
            kv_line("Riwayat", &sessions_txt, TEXT_SOFT),
            kv_line(
                "Konteks",
                if state.meta.ctx_label.is_empty() {
                    state.footer_usage
                } else {
                    &state.meta.ctx_label
                },
                ACCENT_AMBER,
            ),
        ];
        frame.render_widget(
            Paragraph::new(status_lines)
                .wrap(Wrap { trim: true })
                .block(status_block),
            cols[0],
        );

        let quick_block = Block::default()
            .title(Span::styled(
                " ◆ Mulai Cepat (ketik / atau @) ",
                Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(BORDER_MUTED))
            .padding(Padding::horizontal(1));

        let quick_rows = [
            ("/model", "Pilih / ganti model LLM (tersimpan)"),
            ("/resume", "Buka picker sesi percakapan sebelumnya"),
            ("/undo", "Buka picker checkpoint untuk rollback"),
            ("/diff", "Lihat git status & diff workspace"),
            ("/copy", "Salin jawaban asisten ke clipboard"),
            ("/skills", "Buka picker skill & panduan proyek"),
            ("/sandbox", "Aktif/matikan sandbox OS run_bash"),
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
    } else if sections[1].height >= 3 && !any_popup {
        let compact_area = Rect::new(sections[1].x, sections[1].y, sections[1].width, 3);
        let compact_block = Block::default()
            .title(Span::styled(
                " ◆ Ketik / Perintah atau @ File ",
                Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(BORDER_MUTED))
            .padding(Padding::horizontal(1));
        let lines = vec![Line::from(vec![
            Span::styled("/model ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled("model · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("/resume ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled("sesi · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("/diff ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled("git · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("/help ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled("bantuan", Style::default().fg(TEXT_MUTED)),
        ])];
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
    let mut code_lang = String::new();

    for (i, line) in raw_lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            in_code = !in_code;
            if in_code {
                code_lang = rest.trim().to_lowercase();
                let header = if code_lang.is_empty() {
                    "┌─ code ────────────────────────".to_string()
                } else {
                    format!("┌─ {code_lang} ────────────────────────")
                };
                out.push(Line::from(vec![
                    Span::styled(" ┃ ", Style::default().fg(ACCENT_GREEN)),
                    Span::styled(header, Style::default().fg(BORDER_MUTED)),
                ]));
            } else {
                code_lang.clear();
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
            spans.extend(highlight_code_line(&code_lang, line));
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
        } else if line.starts_with('+') && !line.starts_with("+++") {
            spans.push(Span::styled((*line).to_string(), Style::default().fg(ACCENT_GREEN)));
        } else if line.starts_with('-') && !line.starts_with("---") {
            spans.push(Span::styled((*line).to_string(), Style::default().fg(ACCENT_RED)));
        } else if line.starts_with("@@") {
            spans.push(Span::styled((*line).to_string(), Style::default().fg(ACCENT_CYAN)));
        } else {
            spans.extend(parse_inline_spans(line));
        }

        if streaming_cursor && i == last_idx {
            spans.push(Span::styled("▋", Style::default().fg(ACCENT_CYAN)));
        }
        out.push(Line::from(spans));
    }
}

/// Syntax highlighter ringan berbasis lexer karakter untuk Rust, JS/TS, Python, Bash, JSON, TOML/YAML, Go, SQL.
fn highlight_code_line(lang: &str, line: &str) -> Vec<Span<'static>> {
    let base_fg = Color::Rgb(214, 228, 248);
    let comment_style = Style::default()
        .fg(Color::Rgb(112, 128, 152))
        .bg(SURFACE_CODE)
        .add_modifier(Modifier::ITALIC);
    let string_style = Style::default().fg(ACCENT_GREEN).bg(SURFACE_CODE);
    let kw_style = Style::default()
        .fg(ACCENT_PURPLE)
        .bg(SURFACE_CODE)
        .add_modifier(Modifier::BOLD);
    let type_style = Style::default().fg(ACCENT_CYAN).bg(SURFACE_CODE);
    let num_style = Style::default().fg(ACCENT_AMBER).bg(SURFACE_CODE);
    let plain_style = Style::default().fg(base_fg).bg(SURFACE_CODE);

    let hash_comment = matches!(
        lang,
        "py" | "python" | "sh" | "bash" | "zsh" | "shell" | "toml" | "yaml" | "yml"
    );
    let dash_comment = lang == "sql";

    let chars: Vec<char> = line.chars().collect();
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut i = 0;

    while i < chars.len() {
        // Komentar baris penuh (`//`, `#`, `--`)
        if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '/' {
            let rest: String = chars[i..].iter().collect();
            spans.push(Span::styled(rest, comment_style));
            break;
        }
        if hash_comment && chars[i] == '#' {
            let rest: String = chars[i..].iter().collect();
            spans.push(Span::styled(rest, comment_style));
            break;
        }
        if dash_comment && i + 1 < chars.len() && chars[i] == '-' && chars[i + 1] == '-' {
            let rest: String = chars[i..].iter().collect();
            spans.push(Span::styled(rest, comment_style));
            break;
        }

        // String literal (`"..."` atau `'...'`)
        if chars[i] == '"' || chars[i] == '\'' {
            let quote = chars[i];
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            spans.push(Span::styled(s, string_style));
            continue;
        }

        // Angka literal
        if chars[i].is_ascii_digit()
            && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_'))
        {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            spans.push(Span::styled(s, num_style));
            continue;
        }

        // Identifier / keyword / tipe
        if chars[i].is_ascii_alphabetic() || chars[i] == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let style = if is_code_keyword(&word) {
                kw_style
            } else if word
                .chars()
                .next()
                .map(|c| c.is_ascii_uppercase())
                .unwrap_or(false)
                && word.chars().any(|c| c.is_ascii_lowercase())
            {
                type_style
            } else {
                plain_style
            };
            spans.push(Span::styled(word, style));
            continue;
        }

        // Karakter lain dikelompokkan
        let start = i;
        i += 1;
        while i < chars.len()
            && !chars[i].is_ascii_alphanumeric()
            && chars[i] != '_'
            && chars[i] != '"'
            && chars[i] != '\''
            && chars[i] != '/'
            && !(hash_comment && chars[i] == '#')
            && !(dash_comment && chars[i] == '-')
        {
            i += 1;
        }
        let s: String = chars[start..i].iter().collect();
        spans.push(Span::styled(s, plain_style));
    }

    if spans.is_empty() {
        spans.push(Span::styled(String::new(), plain_style));
    }
    spans
}

fn is_code_keyword(w: &str) -> bool {
    matches!(
        w,
        "fn" | "pub"
            | "let"
            | "mut"
            | "const"
            | "static"
            | "struct"
            | "enum"
            | "impl"
            | "trait"
            | "type"
            | "use"
            | "mod"
            | "match"
            | "if"
            | "else"
            | "for"
            | "while"
            | "loop"
            | "in"
            | "break"
            | "continue"
            | "return"
            | "async"
            | "await"
            | "move"
            | "where"
            | "self"
            | "Self"
            | "true"
            | "false"
            | "null"
            | "None"
            | "Some"
            | "Ok"
            | "Err"
            | "function"
            | "var"
            | "class"
            | "import"
            | "export"
            | "from"
            | "default"
            | "try"
            | "catch"
            | "throw"
            | "new"
            | "def"
            | "elif"
            | "pass"
            | "with"
            | "as"
            | "yield"
            | "lambda"
            | "func"
            | "package"
            | "defer"
            | "go"
            | "chan"
            | "interface"
            | "SELECT"
            | "FROM"
            | "WHERE"
            | "INSERT"
            | "UPDATE"
            | "DELETE"
            | "JOIN"
            | "LIMIT"
            | "ORDER"
            | "GROUP"
    )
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
        if state.activity.max_rounds == 0 {
            format!(" · ronde {}", state.activity.round)
        } else {
            format!(" · ronde {}/{}", state.activity.round, state.activity.max_rounds)
        }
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

fn render_file_popup(frame: &mut Frame<'_>, area: Rect, popup: &FilePopupSnapshot<'_>) {
    frame.render_widget(Clear, area);

    let max_rows = area.height.saturating_sub(2) as usize;
    let total = popup.items.len();
    let idx = popup.selected.min(total.saturating_sub(1));

    let counter = if total == 0 {
        "0 file".to_string()
    } else {
        format!("{}/{}", idx + 1, total)
    };

    let title_top = Line::from(vec![
        Span::styled(
            " @ File Workspace ",
            Style::default().fg(ACCENT_PURPLE).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("({counter}) "), Style::default().fg(TEXT_MUTED)),
    ]);
    let title_bottom = Line::from(vec![Span::styled(
        " ↑↓ pilih · Tab/Enter sisipkan path · Esc tutup ",
        Style::default().fg(TEXT_MUTED),
    )]);

    let block = Block::default()
        .title(title_top)
        .title_bottom(title_bottom)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT_PURPLE))
        .padding(Padding::horizontal(1));

    let mut lines: Vec<Line<'static>> = Vec::new();
    if total == 0 {
        lines.push(Line::from(vec![
            Span::styled("  Tidak ada file cocok dengan ", Style::default().fg(TEXT_MUTED)),
            Span::styled(
                format!("@{}", popup.query),
                Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD),
            ),
        ]));
    } else {
        let visible_n = max_rows.max(1);
        let start = idx
            .saturating_sub(visible_n / 2)
            .min(total.saturating_sub(visible_n));
        let end = (start + visible_n).min(total);
        let inner_w = area.width.saturating_sub(4) as usize;

        for (offset, file_path) in popup.items[start..end].iter().enumerate() {
            let real_idx = start + offset;
            let selected = real_idx == idx;
            let row_bg = if selected { SURFACE_SELECT } else { Color::Reset };
            let marker = if selected { "▸ " } else { "  " };
            let shown = truncate_chars(file_path, inner_w.saturating_sub(4));
            let pad = inner_w.saturating_sub(2 + shown.chars().count());
            lines.push(Line::from(vec![
                Span::styled(
                    marker.to_string(),
                    Style::default()
                        .fg(ACCENT_PURPLE)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    shown,
                    Style::default()
                        .fg(if selected { Color::White } else { TEXT_SOFT })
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

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn render_input_and_footer(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    let box_h = area.height.saturating_sub(1).max(3);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(box_h), Constraint::Length(1)])
        .split(area);

    let border_color = if state.busy {
        BORDER_MUTED
    } else if state.slash_popup.is_some() {
        ACCENT_CYAN
    } else if state.file_popup.is_some() {
        ACCENT_PURPLE
    } else {
        ACCENT_BLUE
    };

    let mode_color = if state.mode == "auto" {
        ACCENT_GREEN
    } else {
        ACCENT_AMBER
    };

    let total_input_lines = state.input.split('\n').count();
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
    } else if state.file_popup.is_some() {
        Line::from(vec![Span::styled(
            " @ Sisipkan File ",
            Style::default().fg(ACCENT_PURPLE).add_modifier(Modifier::BOLD),
        )])
    } else if total_input_lines > 1 {
        Line::from(vec![
            Span::styled(" ❯ ", Style::default().fg(ACCENT_CYAN)),
            Span::styled(
                format!("Pesan ({total_input_lines} baris) "),
                Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
            ),
            Span::styled("· Enter kirim · Shift+Enter baris baru ", Style::default().fg(TEXT_MUTED)),
        ])
    } else {
        Line::from(vec![
            Span::styled(" ❯ ", Style::default().fg(ACCENT_CYAN)),
            Span::styled("Pesan", Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            Span::styled(" · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("/", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(" perintah · ", Style::default().fg(TEXT_MUTED)),
            Span::styled("@", Style::default().fg(ACCENT_PURPLE).add_modifier(Modifier::BOLD)),
            Span::styled(" file ", Style::default().fg(TEXT_MUTED)),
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

    let inner_h = box_h.saturating_sub(2).max(1) as usize;
    let input_lines: Vec<Line<'static>> = if !state.input.is_empty() {
        render_multiline_input_lines(state.input, state.cursor, inner_h)
    } else {
        let placeholder = if state.confirm_question.is_some() || state.list_picker.is_some() {
            "pilih opsi pada dialog di atas…"
        } else {
            "Ketik pesan, / perintah, atau @ file…"
        };
        vec![Line::from(vec![
            Span::styled("❯ ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(placeholder, Style::default().fg(TEXT_MUTED)),
        ])]
    };
    frame.render_widget(Paragraph::new(input_lines).block(input_block), rows[0]);

    // Footer kiri & kanan dengan lebar dinamis
    let left = Line::from(vec![
        Span::styled(" /", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" cmd · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("@", Style::default().fg(ACCENT_PURPLE)),
        Span::styled(" file · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("Shift+Enter", Style::default().fg(TEXT_SOFT)),
        Span::styled(" baris · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("↑↓", Style::default().fg(TEXT_SOFT)),
        Span::styled(" riwayat · ", Style::default().fg(TEXT_MUTED)),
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

fn render_multiline_input_lines(input: &str, cursor: usize, max_visible: usize) -> Vec<Line<'static>> {
    let chars: Vec<char> = input.chars().collect();
    let cur = cursor.min(chars.len());

    // Pecah ke baris per `\n` sambil mencatat indeks baris & kolom kursor
    let mut raw_lines: Vec<Vec<char>> = vec![Vec::new()];
    let mut cur_row = 0usize;
    let mut cur_col = 0usize;
    for (idx, &ch) in chars.iter().enumerate() {
        if idx == cur {
            cur_row = raw_lines.len() - 1;
            cur_col = raw_lines[cur_row].len();
        }
        if ch == '\n' {
            raw_lines.push(Vec::new());
        } else {
            raw_lines.last_mut().unwrap().push(ch);
        }
    }
    if cur == chars.len() {
        cur_row = raw_lines.len() - 1;
        cur_col = raw_lines[cur_row].len();
    }

    let total = raw_lines.len();
    let start = if total <= max_visible || cur_row < max_visible {
        0
    } else {
        cur_row + 1 - max_visible
    };
    let end = (start + max_visible).min(total);

    let mut out = Vec::new();
    for (row_idx, row_chars) in raw_lines.iter().enumerate().take(end).skip(start) {
        let prefix = if row_idx == 0 { "❯ " } else { "· " };
        let prefix_color = if row_idx == 0 { ACCENT_CYAN } else { BORDER_MUTED };
        let mut spans = vec![Span::styled(
            prefix.to_string(),
            Style::default().fg(prefix_color).add_modifier(Modifier::BOLD),
        )];
        if row_idx == cur_row {
            let before: String = row_chars[..cur_col].iter().collect();
            let at_cur: String = if cur_col < row_chars.len() {
                row_chars[cur_col].to_string()
            } else {
                " ".to_string()
            };
            let after: String = if cur_col < row_chars.len() {
                row_chars[cur_col + 1..].iter().collect()
            } else {
                String::new()
            };
            if !before.is_empty() {
                spans.push(Span::styled(before, Style::default().fg(Color::White)));
            }
            spans.push(Span::styled(
                at_cur,
                Style::default().bg(ACCENT_CYAN).fg(Color::Black),
            ));
            if !after.is_empty() {
                spans.push(Span::styled(after, Style::default().fg(Color::White)));
            }
        } else {
            let line_str: String = row_chars.iter().collect();
            spans.push(Span::styled(line_str, Style::default().fg(Color::White)));
        }
        out.push(Line::from(spans));
    }
    out
}

fn centered_rect(percent_x: u16, height: u16, area: Rect) -> Rect {
    let h = height.min(area.height.saturating_sub(2)).max(3);
    let y = area.y + area.height.saturating_sub(h) / 2;
    let w = (area.width * percent_x / 100).max(38).min(area.width);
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
            Style::default()
                .bg(ACCENT_GREEN)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" lanjutkan   ", Style::default().fg(TEXT_SOFT)),
        Span::styled(
            " n / Esc ",
            Style::default()
                .bg(ACCENT_RED)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" batalkan", Style::default().fg(TEXT_SOFT)),
    ]));
    let block = Block::default()
        .title(Span::styled(
            " ● Konfirmasi Eksekusi ",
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

fn render_list_picker_overlay(frame: &mut Frame<'_>, area: Rect, picker: &ListPickerState) {
    let filtered = picker.filtered();
    let total = filtered.len();
    let idx = picker.index.min(total.saturating_sub(1));

    let max_list_rows = area.height.saturating_sub(10).clamp(4, 16) as usize;
    let list_rows = total.clamp(2, max_list_rows);
    let modal_h = (list_rows as u16) + 8;
    let rect = centered_rect(86, modal_h, area);
    frame.render_widget(Clear, rect);

    let border_col = match picker.kind {
        PickerKind::Model => ACCENT_CYAN,
        PickerKind::Resume => ACCENT_BLUE,
        PickerKind::Undo => ACCENT_AMBER,
        PickerKind::Skill | PickerKind::SkillInstall => ACCENT_PURPLE,
    };

    let outer_block = Block::default()
        .title(Span::styled(
            format!(" ◆ {} ({} total) ", picker.title, picker.items.len()),
            Style::default().fg(border_col).add_modifier(Modifier::BOLD),
        ))
        .title_bottom(Line::styled(
            " ↑/↓ pilih · PgUp/PgDn/Wheel scroll · Ketik cari · Ctrl+U hapus · Enter pilih · Esc batal ",
            Style::default().fg(TEXT_MUTED),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col))
        .padding(Padding::horizontal(1));
    let inner = outer_block.inner(rect);
    frame.render_widget(outer_block, rect);

    if inner.height < 4 || inner.width < 12 {
        return;
    }

    let modal_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(inner);

    // 1. Kotak Pencarian dedicated di bagian atas modal
    let match_badge = if total == 0 {
        " 0 cocok ".to_string()
    } else {
        format!(" {}/{total} ", idx + 1)
    };
    let search_block = Block::default()
        .title(Span::styled(
            " Cari ",
            Style::default().fg(border_col).add_modifier(Modifier::BOLD),
        ))
        .title(
            Line::styled(match_badge, Style::default().fg(TEXT_MUTED))
                .alignment(Alignment::Right),
        )
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_MUTED))
        .padding(Padding::horizontal(1));

    let placeholder = match picker.kind {
        PickerKind::Skill => {
            "ketik filter skill (atau ketik kata apa saja + Enter untuk cari di skills.sh)…"
        }
        PickerKind::SkillInstall => "ketik untuk menyaring hasil skills.sh, lalu Enter untuk install & aktifkan…",
        PickerKind::Model => "ketik kata kunci (mis. deepseek free, claude, flash)…",
        PickerKind::Resume | PickerKind::Undo => "ketik untuk menyaring daftar…",
    };
    let search_line = if picker.filter.is_empty() {
        Line::from(vec![
            Span::styled("❯ ", Style::default().fg(border_col).add_modifier(Modifier::BOLD)),
            Span::styled(placeholder, Style::default().fg(TEXT_MUTED)),
        ])
    } else {
        Line::from(vec![
            Span::styled("❯ ", Style::default().fg(border_col).add_modifier(Modifier::BOLD)),
            Span::styled(
                picker.filter.clone(),
                Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", Style::default().bg(border_col).fg(Color::Black)),
        ])
    };
    frame.render_widget(Paragraph::new(search_line).block(search_block), modal_chunks[0]);

    // 2. Daftar item yang bisa di-scroll penuh
    let visible_n = modal_chunks[1].height.max(1) as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    if total == 0 {
        let msg = if picker.allow_literal && !picker.filter.trim().is_empty() {
            format!(
                "  Tidak ada yang cocok — Enter untuk memakai \"{}\" sebagai ID literal",
                picker.filter
            )
        } else {
            "  Tidak ada item yang cocok".to_string()
        };
        lines.push(Line::styled(msg, Style::default().fg(ACCENT_AMBER)));
    } else {
        let start = idx
            .saturating_sub(visible_n / 2)
            .min(total.saturating_sub(visible_n));
        let end = (start + visible_n).min(total);
        let inner_w = modal_chunks[1].width as usize;
        let num_w = total.to_string().len().max(2);

        for (i, item) in filtered[start..end].iter().enumerate() {
            let real_idx = start + i;
            let selected = real_idx == idx;
            let row_bg = if selected { SURFACE_SELECT } else { Color::Reset };
            let marker = if selected { "▸ " } else { "  " };
            let num = format!("{marker}{:>width$}. ", real_idx + 1, width = num_w);
            let badge_str = if item.badge.is_empty() {
                String::new()
            } else {
                format!("  {}", item.badge)
            };
            let sec_str = if item.secondary.is_empty() {
                String::new()
            } else {
                format!("  — {}", item.secondary)
            };
            let avail_sec = inner_w.saturating_sub(
                num.chars().count() + item.primary.chars().count() + badge_str.chars().count(),
            );
            let clipped_sec = if avail_sec > 4 && !sec_str.is_empty() {
                truncate_chars(&sec_str, avail_sec)
            } else {
                String::new()
            };
            let used = num.chars().count()
                + item.primary.chars().count()
                + clipped_sec.chars().count()
                + badge_str.chars().count();
            let pad = inner_w.saturating_sub(used);

            lines.push(Line::from(vec![
                Span::styled(
                    num,
                    Style::default()
                        .fg(if selected { border_col } else { TEXT_MUTED })
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    item.primary.clone(),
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
                    clipped_sec,
                    Style::default()
                        .fg(if selected { TEXT_SOFT } else { TEXT_MUTED })
                        .bg(row_bg),
                ),
                Span::styled(
                    badge_str,
                    Style::default()
                        .fg(if item.badge.contains("AKTIF") {
                            ACCENT_GREEN
                        } else if item.badge == "[skills.sh]" {
                            ACCENT_CYAN
                        } else if item.badge == "[lokal]" {
                            ACCENT_AMBER
                        } else {
                            TEXT_MUTED
                        })
                        .bg(row_bg)
                        .add_modifier(if item.badge.contains("AKTIF") || item.badge == "[skills.sh]" {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(" ".repeat(pad), Style::default().bg(row_bg)),
            ]));
        }
    }

    frame.render_widget(Paragraph::new(lines), modal_chunks[1]);
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let total = s.chars().count();
    for (i, ch) in s.chars().enumerate() {
        if i + 1 >= max_chars && total > max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}
