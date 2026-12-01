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

#[derive(Debug, Clone)]
pub struct SubagentStatus {
    pub id: usize,
    pub role: String,
    pub task: String,
    pub round: usize,
    pub status: String,
    pub logs: Vec<String>,
    pub done: bool,
    pub error: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SubagentMonitorState {
    pub selected_idx: usize,
    pub scroll_from_bottom: u16,
}

#[derive(Debug, Clone, Default)]
pub struct ActivityState {
    pub phase: String,
    pub round: usize,
    pub max_rounds: usize,
    pub reasoning: String,
    pub tool_output: String,
    pub live_text: String,
    pub subagents: Vec<SubagentStatus>,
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
    pub selection: Option<TextSelection>,
    pub mouse_capture: bool,
    pub status_toast: Option<&'a str>,
    pub queued_prompts: &'a [String],
    pub subagent_monitor: Option<&'a SubagentMonitorState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPos {
    pub row: usize,
    pub col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    pub anchor: TextPos,
    pub focus: TextPos,
}

impl TextSelection {
    pub fn normalized(self) -> (TextPos, TextPos) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.focus
    }
}

#[derive(Debug, Clone)]
pub struct HistoryRow {
    pub cells: Vec<(char, Style)>,
    pub gutter_cols: usize,
    pub soft_wrapped: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ChatViewport {
    pub rect: Rect,
    pub scroll_y: usize,
    pub total_rows: usize,
}

#[derive(Debug, Default)]
pub struct HistoryCache {
    pub sig: u64,
    pub width: u16,
    pub rows: Vec<HistoryRow>,
}

fn hash_edge_bytes(mut h: u64, s: &str) -> u64 {
    let b = s.as_bytes();
    for byte in b.iter().take(16).chain(b.iter().rev().take(16)) {
        h = h.wrapping_mul(1_099_511_628_211) ^ u64::from(*byte);
    }
    h
}

fn compute_history_sig(state: &UiSnapshot<'_>) -> u64 {
    let mut h: u64 = (state.blocks.len() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= u64::from(state.busy);
    h = h.rotate_left(7) ^ (state.activity.live_text.len() as u64);
    for byte in state.activity.live_text.as_bytes().iter().rev().take(16) {
        h = h.wrapping_mul(1_099_511_628_211) ^ u64::from(*byte);
    }
    for b in state.blocks {
        match b {
            RenderBlock::User { text } => {
                h = h.wrapping_mul(1_099_511_628_211) ^ (text.len() as u64).wrapping_add(1);
                h = hash_edge_bytes(h, text);
            }
            RenderBlock::Assistant { text } => {
                h = h.wrapping_mul(1_099_511_628_211) ^ (text.len() as u64).wrapping_add(2);
                h = hash_edge_bytes(h, text);
            }
            RenderBlock::Tool {
                name,
                summary,
                result,
                error,
                ..
            } => {
                h = h.wrapping_mul(1_099_511_628_211)
                    ^ ((name.len() + summary.len() + result.len()) as u64)
                    ^ u64::from(*error);
                h = hash_edge_bytes(h, result);
            }
        }
    }
    h
}

const INPUT_MAX_VISIBLE_ROWS: usize = 8;

fn input_text_width(area_width: u16) -> usize {
    // Border kiri+kanan (2) + Padding::horizontal(1) (2) + prefix `"❯ "` (2) + sel kursor akhir (1)
    area_width.saturating_sub(7).max(1) as usize
}

fn has_active_subagents(state: &UiSnapshot<'_>) -> bool {
    state.activity.subagents.iter().any(|s| s.id >= 100 && !s.done)
}

fn format_subagent_tag(id: usize) -> String {
    if id >= 100 {
        format!("BG#{}", id - 100)
    } else {
        format!("#{id}")
    }
}

fn activity_inner_rows(state: &UiSnapshot<'_>) -> usize {
    let mut rows = 0usize;
    if !state.activity.subagents.is_empty() {
        let sub_cnt = state.activity.subagents.len().min(4);
        rows += sub_cnt;
        let focus_sub = state
            .activity
            .subagents
            .iter()
            .rev()
            .find(|s| !s.done && !s.logs.is_empty())
            .or_else(|| state.activity.subagents.iter().rev().find(|s| !s.logs.is_empty()));
        if let Some(sub) = focus_sub {
            rows += sub.logs.len().min(3);
        }
    }
    if !state.activity.reasoning.trim().is_empty() && state.activity.live_text.is_empty() {
        rows += state.activity.reasoning.trim().lines().count().min(4);
    }
    if !state.activity.tool_output.trim().is_empty() {
        rows += state.activity.tool_output.trim_end().lines().count().min(4);
    }
    rows.max(1)
}

fn layout_sections_with_input(
    area: Rect,
    state: &UiSnapshot<'_>,
) -> Option<([Rect; 5], WrappedInput)> {
    if area.width < 8 || area.height < 6 {
        return None;
    }

    let top_h: u16 = if area.height >= 12 { 2 } else { 0 };
    let wrapped = if state.input.is_empty() {
        WrappedInput {
            rows: Vec::new(),
            cur_row: 0,
        }
    } else {
        wrap_input_visual_lines(state.input, state.cursor, input_text_width(area.width))
    };
    let input_line_count = wrapped.rows.len().clamp(1, INPUT_MAX_VISIBLE_ROWS) as u16;
    let queue_h: u16 = u16::from(!state.queued_prompts.is_empty());
    let input_box_h = input_line_count + 2;
    let input_h = (input_box_h + 1 + queue_h).min(area.height.saturating_sub(top_h + 3).max(4));

    let show_activity = state.busy || has_active_subagents(state);
    let activity_h: u16 = if show_activity {
        ((activity_inner_rows(state) as u16) + 2)
            .min(13)
            .min(area.height.saturating_sub(top_h + input_h + 3))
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
    Some(([chunks[0], chunks[1], chunks[2], chunks[3], chunks[4]], wrapped))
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
    let mut tmp = HistoryCache::default();
    let _ = render_ui_cached(frame, state, &mut tmp);
}

pub fn render_ui_cached(
    frame: &mut Frame<'_>,
    state: &UiSnapshot<'_>,
    cache: &mut HistoryCache,
) -> Option<ChatViewport> {
    let area = frame.area();
    let (chunks, wrapped) = layout_sections_with_input(area, state)?;

    if chunks[0].height > 0 {
        render_top_bar(frame, chunks[0], state);
    }

    let captured = if state.blocks.is_empty() && !state.busy {
        render_welcome(frame, chunks[1], state);
        None
    } else {
        render_history(frame, chunks[1], state, cache)
    };

    if (state.busy || has_active_subagents(state)) && chunks[2].height >= 3 {
        render_activity(frame, chunks[2], state);
    }

    if chunks[3].height >= 3 {
        if let Some(ref popup) = state.slash_popup {
            render_slash_popup(frame, chunks[3], popup);
        } else if let Some(ref fpop) = state.file_popup {
            render_file_popup(frame, chunks[3], fpop);
        }
    }

    render_input_and_footer(frame, chunks[4], state, &wrapped);

    // Overlay modal (ConfirmDialog, Unified ListPicker, atau Subagent Monitor)
    if let Some(question) = state.confirm_question {
        render_confirm_overlay(frame, area, question);
    } else if let Some(picker) = state.list_picker {
        render_list_picker_overlay(frame, area, picker);
    } else if let Some(monitor) = state.subagent_monitor {
        render_subagent_monitor_overlay(frame, area, state, monitor);
    }

    captured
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
    if let Some(toast) = state.status_toast {
        right_spans.push(Span::styled(
            format!("[{toast}] "),
            Style::default().fg(ACCENT_GREEN).add_modifier(Modifier::BOLD),
        ));
    }
    if !state.mouse_capture {
        right_spans.push(Span::styled(
            "[SELECT] ",
            Style::default().fg(ACCENT_PURPLE).add_modifier(Modifier::BOLD),
        ));
    }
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

struct LogicalLine {
    gutter: usize,
    cont_prefix: Vec<(char, Style)>,
    line: Line<'static>,
}

fn rail_cells(text: &str, style: Style) -> Vec<(char, Style)> {
    text.chars().map(|ch| (ch, style)).collect()
}

fn build_history_logical_lines(state: &UiSnapshot<'_>) -> Vec<LogicalLine> {
    let mut lines: Vec<LogicalLine> = Vec::new();
    lines.push(LogicalLine {
        gutter: 0,
        cont_prefix: Vec::new(),
        line: Line::raw(""),
    });

    let user_cont = rail_cells(" ┃   ", Style::default().fg(ACCENT_BLUE));
    let tool_hdr_cont = rail_cells("  │   ", Style::default().fg(BORDER_MUTED));
    let tool_body_cont = rail_cells("  │ ", Style::default().fg(BORDER_MUTED));

    for block in state.blocks {
        match block {
            RenderBlock::User { text } => {
                for (i, l) in text.split('\n').enumerate() {
                    let line = if i == 0 {
                        Line::from(vec![
                            Span::styled(" ┃ ", Style::default().fg(ACCENT_BLUE)),
                            Span::styled(
                                "❯ ",
                                Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                l.to_string(),
                                Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                            ),
                        ])
                    } else {
                        Line::from(vec![
                            Span::styled(" ┃ ", Style::default().fg(ACCENT_BLUE)),
                            Span::raw("  "),
                            Span::styled(l.to_string(), Style::default().fg(Color::White)),
                        ])
                    };
                    lines.push(LogicalLine {
                        gutter: 5,
                        cont_prefix: user_cont.clone(),
                        line,
                    });
                }
                lines.push(LogicalLine {
                    gutter: 0,
                    cont_prefix: Vec::new(),
                    line: Line::raw(""),
                });
            }
            RenderBlock::Assistant { text } => {
                push_markdown_lines(&mut lines, text, false);
                lines.push(LogicalLine {
                    gutter: 0,
                    cont_prefix: Vec::new(),
                    line: Line::raw(""),
                });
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
                lines.push(LogicalLine {
                    gutter: 5,
                    cont_prefix: tool_hdr_cont.clone(),
                    line: Line::from(vec![
                        Span::styled("  ╭─ ", Style::default().fg(BORDER_MUTED)),
                        Span::styled(
                            format!("{icon} {name}"),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(format!(" {summary}"), Style::default().fg(TEXT_SOFT)),
                        Span::styled(dur, Style::default().fg(TEXT_MUTED)),
                    ]),
                });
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
                    lines.push(LogicalLine {
                        gutter: 4,
                        cont_prefix: tool_body_cont.clone(),
                        line: Line::from(vec![
                            Span::styled("  │ ", Style::default().fg(BORDER_MUTED)),
                            Span::styled(l.to_string(), Style::default().fg(line_color)),
                        ]),
                    });
                }
                let total_result_lines = result.lines().count();
                if total_result_lines > 10 {
                    lines.push(LogicalLine {
                        gutter: 4,
                        cont_prefix: tool_body_cont.clone(),
                        line: Line::from(vec![
                            Span::styled("  │ ", Style::default().fg(BORDER_MUTED)),
                            Span::styled(
                                format!("… (+{} baris lagi)", total_result_lines - 10),
                                Style::default().fg(TEXT_MUTED).add_modifier(Modifier::ITALIC),
                            ),
                        ]),
                    });
                }
                lines.push(LogicalLine {
                    gutter: 4,
                    cont_prefix: Vec::new(),
                    line: Line::styled("  ╰─", Style::default().fg(BORDER_MUTED)),
                });
                lines.push(LogicalLine {
                    gutter: 0,
                    cont_prefix: Vec::new(),
                    line: Line::raw(""),
                });
            }
        }
    }

    if state.busy && !state.activity.live_text.is_empty() {
        push_markdown_lines(&mut lines, &state.activity.live_text, true);
        lines.push(LogicalLine {
            gutter: 0,
            cont_prefix: Vec::new(),
            line: Line::raw(""),
        });
    }

    lines
}

fn wrap_logical_line_cells(item: &LogicalLine, width: usize, out: &mut Vec<HistoryRow>) {
    let w = width.max(1);
    let mut cells: Vec<(char, Style)> = Vec::new();
    for span in &item.line.spans {
        let base_style = item.line.style.patch(span.style);
        for ch in span.content.chars() {
            if ch == '\r' {
                continue;
            }
            if ch == '\t' {
                for _ in 0..4 {
                    cells.push((' ', base_style));
                }
            } else {
                cells.push((ch, base_style));
            }
        }
    }

    if cells.is_empty() {
        out.push(HistoryRow {
            cells,
            gutter_cols: item.gutter,
            soft_wrapped: false,
        });
        return;
    }

    // Jika lebar pane cukup, setiap baris lanjutan tetap memakai rail vertikal kiri
    let use_cont_prefix = !item.cont_prefix.is_empty() && item.cont_prefix.len() * 2 < w;
    let mut idx = 0usize;
    let mut first = true;
    while idx < cells.len() {
        let prefix: &[(char, Style)] = if !first && use_cont_prefix {
            &item.cont_prefix
        } else {
            &[]
        };
        let avail = w.saturating_sub(prefix.len()).max(1);
        let remaining = cells.len() - idx;
        let cut = if remaining <= avail {
            cells.len()
        } else {
            let hard_end = idx + avail;
            let min_break = idx + (avail / 3).max(1);
            let mut chosen = hard_end;
            for j in (min_break..=hard_end.saturating_sub(1)).rev() {
                if cells[j].0 == ' ' {
                    chosen = j + 1;
                    break;
                }
            }
            chosen
        };
        let mut row_cells = Vec::with_capacity(prefix.len() + (cut - idx));
        row_cells.extend_from_slice(prefix);
        row_cells.extend_from_slice(&cells[idx..cut]);
        out.push(HistoryRow {
            cells: row_cells,
            gutter_cols: if first { item.gutter } else { prefix.len() },
            soft_wrapped: !first,
        });
        idx = cut;
        first = false;
    }
}

pub fn build_history_rows(state: &UiSnapshot<'_>, width: usize) -> Vec<HistoryRow> {
    let logical = build_history_logical_lines(state);
    let mut out = Vec::with_capacity(logical.len());
    for item in &logical {
        wrap_logical_line_cells(item, width, &mut out);
    }
    out
}

pub fn chat_viewport(area: Rect, state: &UiSnapshot<'_>) -> Option<(ChatViewport, Vec<HistoryRow>)> {
    if state.blocks.is_empty() && !state.busy {
        return None;
    }
    let (chunks, _) = layout_sections_with_input(area, state)?;
    let chat_rect = chunks[1];
    if chat_rect.width == 0 || chat_rect.height == 0 {
        return None;
    }
    let rows = build_history_rows(state, chat_rect.width as usize);
    let view_h = chat_rect.height as usize;
    let total_rows = rows.len();
    let max_scroll = total_rows.saturating_sub(view_h);
    let scroll_y = max_scroll.saturating_sub(state.scroll_from_bottom as usize);
    Some((
        ChatViewport {
            rect: chat_rect,
            scroll_y,
            total_rows,
        },
        rows,
    ))
}

pub fn expand_word_at(rows: &[HistoryRow], pos: TextPos) -> TextSelection {
    let Some(row) = rows.get(pos.row) else {
        return TextSelection { anchor: pos, focus: pos };
    };
    if row.cells.is_empty() {
        return TextSelection { anchor: pos, focus: pos };
    }
    let col = pos.col.min(row.cells.len() - 1);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    if !is_word(row.cells[col].0) {
        let p = TextPos { row: pos.row, col };
        return TextSelection { anchor: p, focus: p };
    }
    let mut left = col;
    while left > row.gutter_cols.min(col) && is_word(row.cells[left - 1].0) {
        left -= 1;
    }
    let mut right = col;
    while right + 1 < row.cells.len() && is_word(row.cells[right + 1].0) {
        right += 1;
    }
    TextSelection {
        anchor: TextPos { row: pos.row, col: left },
        focus: TextPos { row: pos.row, col: right },
    }
}

pub fn extract_selected_text(rows: &[HistoryRow], sel: TextSelection) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let (start, end) = sel.normalized();
    let r_start = start.row.min(rows.len() - 1);
    let r_end = end.row.min(rows.len() - 1);
    let mut out = String::new();

    for r in r_start..=r_end {
        let row = &rows[r];
        if r > r_start && !row.soft_wrapped {
            out.push('\n');
        }
        let raw_c0 = if r == r_start { start.col } else { 0 }.min(row.cells.len());
        let raw_c1 = if r == r_end {
            end.col.saturating_add(1).min(row.cells.len())
        } else {
            row.cells.len()
        };
        let skip_gutter_only = raw_c1 <= row.gutter_cols && (r > r_start || r < r_end);
        let c0 = if raw_c0 < row.gutter_cols && raw_c1 > row.gutter_cols {
            row.gutter_cols
        } else {
            raw_c0
        };
        if !skip_gutter_only && c0 < raw_c1 {
            let seg: String = row.cells[c0..raw_c1].iter().map(|(ch, _)| *ch).collect();
            let next_soft = rows.get(r + 1).is_some_and(|nxt| nxt.soft_wrapped);
            if raw_c1 == row.cells.len() && (!next_soft || r == r_end) {
                out.push_str(seg.trim_end());
            } else {
                out.push_str(&seg);
            }
        }
    }
    out
}

fn row_to_highlighted_line(
    row: &HistoryRow,
    doc_row: usize,
    sel_bounds: Option<(TextPos, TextPos)>,
) -> Line<'static> {
    if row.cells.is_empty() {
        return Line::raw("");
    }
    let hl_style = Style::default()
        .bg(Color::Rgb(54, 96, 158))
        .fg(Color::White);

    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut cur_style = row.cells[0].1;
    let cell_style = |col: usize, base: Style| -> Style {
        let Some((s, e)) = sel_bounds else {
            return base;
        };
        let pos = TextPos { row: doc_row, col };
        if pos >= s && pos <= e {
            base.patch(hl_style)
        } else {
            base
        }
    };

    cur_style = cell_style(0, cur_style);
    let mut buf = String::new();
    for (col, &(ch, base_style)) in row.cells.iter().enumerate() {
        let st = cell_style(col, base_style);
        if col == 0 || st == cur_style {
            buf.push(ch);
        } else {
            spans.push(Span::styled(std::mem::take(&mut buf), cur_style));
            cur_style = st;
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        spans.push(Span::styled(buf, cur_style));
    }
    Line::from(spans)
}

fn render_history(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &UiSnapshot<'_>,
    cache: &mut HistoryCache,
) -> Option<ChatViewport> {
    if area.width == 0 || area.height == 0 {
        return None;
    }
    let sig = compute_history_sig(state);
    if cache.sig != sig || cache.width != area.width {
        cache.rows = build_history_rows(state, area.width as usize);
        cache.sig = sig;
        cache.width = area.width;
    }
    let view_h = area.height as usize;
    let total_rows = cache.rows.len();
    let max_scroll = total_rows.saturating_sub(view_h);
    let scroll_y = max_scroll.saturating_sub(state.scroll_from_bottom as usize);
    let sel_bounds = state.selection.map(|s| s.normalized());

    let visible: Vec<Line<'static>> = cache
        .rows
        .iter()
        .enumerate()
        .skip(scroll_y)
        .take(view_h)
        .map(|(doc_row, row)| row_to_highlighted_line(row, doc_row, sel_bounds))
        .collect();

    frame.render_widget(Paragraph::new(visible), area);
    Some(ChatViewport {
        rect: area,
        scroll_y,
        total_rows,
    })
}

fn push_markdown_lines(out: &mut Vec<LogicalLine>, text: &str, streaming_cursor: bool) {
    let raw_lines: Vec<&str> = if text.is_empty() {
        vec![""]
    } else {
        text.split('\n').collect()
    };
    let last_idx = raw_lines.len().saturating_sub(1);
    let mut in_code = false;
    let mut code_lang = String::new();

    let prose_rail = rail_cells(" ┃ ", Style::default().fg(ACCENT_GREEN));
    let bullet_rail = rail_cells(" ┃   ", Style::default().fg(ACCENT_GREEN));
    let mut code_rail = rail_cells(" ┃ ", Style::default().fg(ACCENT_GREEN));
    code_rail.extend(rail_cells("│ ", Style::default().fg(BORDER_MUTED)));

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
                out.push(LogicalLine {
                    gutter: 3,
                    cont_prefix: prose_rail.clone(),
                    line: Line::from(vec![
                        Span::styled(" ┃ ", Style::default().fg(ACCENT_GREEN)),
                        Span::styled(header, Style::default().fg(BORDER_MUTED)),
                    ]),
                });
            } else {
                code_lang.clear();
                out.push(LogicalLine {
                    gutter: 3,
                    cont_prefix: prose_rail.clone(),
                    line: Line::from(vec![
                        Span::styled(" ┃ ", Style::default().fg(ACCENT_GREEN)),
                        Span::styled("└───────────────────────────────", Style::default().fg(BORDER_MUTED)),
                    ]),
                });
            }
            continue;
        }

        let mut gutter = 3;
        let mut cont_prefix = prose_rail.clone();
        let mut spans: Vec<Span<'static>> = vec![Span::styled(" ┃ ", Style::default().fg(ACCENT_GREEN))];
        if in_code {
            gutter = 5;
            cont_prefix = code_rail.clone();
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
            gutter = 5;
            cont_prefix = bullet_rail.clone();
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
        out.push(LogicalLine {
            gutter,
            cont_prefix,
            line: Line::from(spans),
        });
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
    let raw_phase = if state.busy {
        if state.activity.phase.is_empty() {
            "Memproses…".to_string()
        } else {
            state.activity.phase.clone()
        }
    } else {
        let active_bg = state
            .activity
            .subagents
            .iter()
            .filter(|s| s.id >= 100 && !s.done)
            .count();
        format!("Subagent aktif ({active_bg} background)")
    };
    let round_str = if state.busy && state.activity.round > 0 {
        if state.activity.max_rounds == 0 {
            format!(" · ronde {}", state.activity.round)
        } else {
            format!(" · ronde {}/{}", state.activity.round, state.activity.max_rounds)
        }
    } else {
        String::new()
    };
    let time_str = if state.busy && state.elapsed_ms > 0 {
        format!(" · {}", format_duration(state.elapsed_ms))
    } else {
        String::new()
    };
    let meta_len = round_str.chars().count() + time_str.chars().count() + 8;
    let phase = truncate_chars(&raw_phase, (area.width as usize).saturating_sub(meta_len).max(12));

    let title = Line::from(vec![
        Span::styled(format!(" {spin} "), Style::default().fg(ACCENT_CYAN)),
        Span::styled(
            phase,
            Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("{round_str}{time_str} "), Style::default().fg(TEXT_MUTED)),
    ]);

    let bottom_hint = if !state.busy && has_active_subagents(state) {
        " Ctrl+O log subagent · Esc hentikan background "
    } else if !state.activity.subagents.is_empty() {
        " Ctrl+O log subagent · Esc hentikan "
    } else {
        " Esc hentikan proses "
    };
    let mut block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT_CYAN))
        .padding(Padding::horizontal(1));
    if area.width >= 38 {
        block = block.title_bottom(
            Line::styled(bottom_hint, Style::default().fg(TEXT_MUTED)).alignment(Alignment::Right),
        );
    }

    let mut lines: Vec<Line<'static>> = Vec::new();
    let max_line_w = area.width.saturating_sub(6) as usize;

    if !state.activity.subagents.is_empty() {
        let total_sub = state.activity.subagents.len();
        let skip_sub = total_sub.saturating_sub(4);
        for sub in state.activity.subagents.iter().skip(skip_sub) {
            let (glyph, glyph_color) = if sub.done && sub.error {
                ("✗", ACCENT_RED)
            } else if sub.done {
                ("✓", ACCENT_GREEN)
            } else {
                (spin, ACCENT_CYAN)
            };
            let role_color = match sub.role.as_str() {
                "explorer" => ACCENT_CYAN,
                "reviewer" => ACCENT_AMBER,
                _ => ACCENT_PURPLE,
            };
            let round_part = if sub.round > 0 {
                format!(" r{}", sub.round)
            } else {
                String::new()
            };
            let tag = format_subagent_tag(sub.id);
            let hdr_prefix = format!("{tag} [{}]{round_part} ", sub.role);
            let task_clip = truncate_chars(&sub.task, 24);
            let suffix_len = hdr_prefix.chars().count() + task_clip.chars().count() + 8;
            let status_clip = truncate_chars(
                &sub.status,
                max_line_w.saturating_sub(suffix_len).max(16),
            );
            let mut spans = vec![
                Span::styled(format!("{glyph} "), Style::default().fg(glyph_color)),
                Span::styled(
                    hdr_prefix,
                    Style::default().fg(role_color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("· {status_clip}"),
                    Style::default().fg(if sub.done && sub.error {
                        ACCENT_RED
                    } else if sub.done {
                        ACCENT_GREEN
                    } else {
                        Color::White
                    }),
                ),
            ];
            if !task_clip.is_empty() {
                spans.push(Span::styled(
                    format!(" ({task_clip})"),
                    Style::default().fg(TEXT_MUTED),
                ));
            }
            lines.push(Line::from(spans));
        }

        // Tampilkan 3 langkah log terakhir dari subagent yang sedang aktif agar langsung terbaca!
        let focus_sub = state
            .activity
            .subagents
            .iter()
            .rev()
            .find(|s| !s.done && !s.logs.is_empty())
            .or_else(|| state.activity.subagents.iter().rev().find(|s| !s.logs.is_empty()));
        if let Some(sub) = focus_sub {
            let log_n = sub.logs.len().min(3);
            let start_l = sub.logs.len() - log_n;
            let focus_tag = format_subagent_tag(sub.id);
            for (k, entry) in sub.logs.iter().enumerate().skip(start_l) {
                let branch = if k + 1 == sub.logs.len() { "└─" } else { "├─" };
                let entry_clip = truncate_chars(entry, max_line_w.saturating_sub(10).max(16));
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {branch} {focus_tag} "),
                        Style::default().fg(BORDER_MUTED),
                    ),
                    Span::styled(entry_clip, Style::default().fg(TEXT_SOFT)),
                ]));
            }
        }
    }

    if !state.activity.reasoning.trim().is_empty() && state.activity.live_text.is_empty() {
        let tail: Vec<&str> = state.activity.reasoning.trim().lines().rev().take(4).collect();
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
            .take(4)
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

fn render_input_and_footer(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &UiSnapshot<'_>,
    wrapped: &WrappedInput,
) {
    let queue_h: u16 = if !state.queued_prompts.is_empty() && area.height >= 5 {
        1
    } else {
        0
    };
    let box_h = area.height.saturating_sub(1 + queue_h).max(3);
    let rows = if queue_h == 1 {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(box_h),
                Constraint::Length(1),
            ])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(box_h), Constraint::Length(1)])
            .split(area)
    };
    let (input_rect, footer_rect) = if queue_h == 1 {
        let q_count = state.queued_prompts.len();
        let first_q = truncate_chars(&state.queued_prompts[0], area.width.saturating_sub(36) as usize);
        let q_line = Line::from(vec![
            Span::styled(
                format!(" 📥 Antrean ({q_count}): "),
                Style::default().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD),
            ),
            Span::styled(first_q, Style::default().fg(Color::White)),
            Span::styled("  · Alt+X hapus antrean", Style::default().fg(TEXT_MUTED)),
        ]);
        frame.render_widget(Paragraph::new(q_line), rows[0]);
        (rows[1], rows[2])
    } else {
        (rows[0], rows[1])
    };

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

    let total_input_lines = wrapped.rows.len().max(1);
    let inner_h = box_h.saturating_sub(2).max(1) as usize;
    let top_left = if state.busy {
        let active_subs = state
            .activity
            .subagents
            .iter()
            .filter(|s| !s.done)
            .count();
        let total_subs = state.activity.subagents.len();
        let msg = if total_subs > 0 {
            format!(" ● Agent + {active_subs}/{total_subs} subagent · Enter kirim/antre · Ctrl+O pantau · Esc stop ")
        } else {
            " ● Agent bekerja… (Enter antre prompt · Esc stop · Ctrl+C keluar) ".to_string()
        };
        Line::from(vec![Span::styled(
            msg,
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
        let total_chars = if state.input.is_ascii() {
            state.input.len()
        } else {
            state.input.chars().count()
        };
        Line::from(vec![
            Span::styled(" ❯ ", Style::default().fg(ACCENT_CYAN)),
            Span::styled(
                format!("Pesan ({total_input_lines} baris · {total_chars} kar) "),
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

    let input_lines: Vec<Line<'static>> = if !state.input.is_empty() {
        render_wrapped_input_lines(wrapped, inner_h)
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
    frame.render_widget(Paragraph::new(input_lines).block(input_block), input_rect);

    // Footer kiri & kanan dengan lebar dinamis
    let left = Line::from(vec![
        Span::styled(" /", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" cmd · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("@", Style::default().fg(ACCENT_PURPLE)),
        Span::styled(" file · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("Ctrl+O", Style::default().fg(TEXT_SOFT)),
        Span::styled(" subagent · ", Style::default().fg(TEXT_MUTED)),
        Span::styled("Drag", Style::default().fg(TEXT_SOFT)),
        Span::styled("/", Style::default().fg(TEXT_MUTED)),
        Span::styled("Alt+M", Style::default().fg(TEXT_SOFT)),
        Span::styled(" salin · ", Style::default().fg(TEXT_MUTED)),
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
        .split(footer_rect);

    frame.render_widget(Paragraph::new(left), footer_cols[0]);
    frame.render_widget(
        Paragraph::new(right_line).alignment(Alignment::Right),
        footer_cols[1],
    );
}

#[derive(Debug, Clone)]
pub struct WrappedInputRow {
    pub text: String,
    pub hard_idx: usize,
    pub soft_cont: bool,
    pub cursor_col: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct WrappedInput {
    pub rows: Vec<WrappedInputRow>,
    pub cur_row: usize,
}

fn push_input_line_wrapped(
    line: &str,
    hard_idx: usize,
    cur_in_line: Option<usize>,
    w: usize,
    rows: &mut Vec<WrappedInputRow>,
    cur_row: &mut usize,
    scratch: &mut Vec<char>,
) {
    if line.is_ascii() && !line.contains('\t') {
        let bytes = line.as_bytes();
        let len = bytes.len();
        let cur_at_end = cur_in_line == Some(len);
        let eff_len = len + usize::from(cur_at_end);
        if eff_len == 0 {
            rows.push(WrappedInputRow {
                text: String::new(),
                hard_idx,
                soft_cont: false,
                cursor_col: None,
            });
            return;
        }
        let mut start = 0usize;
        let mut soft_cont = false;
        while start < eff_len {
            let rem = eff_len - start;
            let cut = if rem <= w {
                eff_len
            } else {
                let hard_end = start + w;
                let min_break = start + (w / 3).max(1);
                let mut chosen = hard_end;
                for j in (min_break..=hard_end.saturating_sub(1)).rev() {
                    if j < len && bytes[j] == b' ' {
                        chosen = j + 1;
                        break;
                    }
                }
                chosen
            };
            let slice_end = cut.min(len);
            let mut text = line[start..slice_end].to_string();
            if cut > len {
                text.push(' ');
            }
            let cursor_col = cur_in_line
                .filter(|&c| c >= start && c < cut)
                .map(|c| {
                    *cur_row = rows.len();
                    c - start
                });
            rows.push(WrappedInputRow {
                text,
                hard_idx,
                soft_cont,
                cursor_col,
            });
            start = cut;
            soft_cont = true;
        }
        return;
    }

    scratch.clear();
    let mut expanded_cur: Option<usize> = None;
    let mut raw_ci = 0usize;
    for ch in line.chars() {
        if ch == '\r' {
            continue;
        }
        if cur_in_line == Some(raw_ci) {
            expanded_cur = Some(scratch.len());
        }
        raw_ci += 1;
        if ch == '\t' {
            scratch.extend([' ', ' ', ' ', ' ']);
        } else {
            scratch.push(ch);
        }
    }
    if cur_in_line == Some(raw_ci) {
        expanded_cur = Some(scratch.len());
        scratch.push(' ');
    }
    if scratch.is_empty() {
        rows.push(WrappedInputRow {
            text: String::new(),
            hard_idx,
            soft_cont: false,
            cursor_col: None,
        });
        return;
    }
    let mut start = 0usize;
    let mut soft_cont = false;
    while start < scratch.len() {
        let rem = scratch.len() - start;
        let cut = if rem <= w {
            scratch.len()
        } else {
            let hard_end = start + w;
            let min_break = start + (w / 3).max(1);
            let mut chosen = hard_end;
            for j in (min_break..=hard_end.saturating_sub(1)).rev() {
                if scratch[j] == ' ' {
                    chosen = j + 1;
                    break;
                }
            }
            chosen
        };
        let cursor_col = expanded_cur
            .filter(|&c| c >= start && c < cut)
            .map(|c| {
                *cur_row = rows.len();
                c - start
            });
        let text: String = scratch[start..cut].iter().collect();
        rows.push(WrappedInputRow {
            text,
            hard_idx,
            soft_cont,
            cursor_col,
        });
        start = cut;
        soft_cont = true;
    }
}

/// Pecah input multi-baris sekaligus soft-wrap sesuai lebar kotak input (`text_width`)
/// dengan jalur cepat zero-alloc untuk ASCII sehingga teks copy-paste raksasa tetap mulus.
pub fn wrap_input_visual_lines(input: &str, cursor: usize, text_width: usize) -> WrappedInput {
    let w = text_width.max(1);
    let pure_ascii = input.is_ascii() && !input.contains('\r');
    let total_chars = if pure_ascii {
        input.len()
    } else {
        input.chars().filter(|&c| c != '\r').count()
    };
    let cur = cursor.min(total_chars);

    let mut rows: Vec<WrappedInputRow> = Vec::new();
    let mut cur_row = 0usize;
    let mut scratch: Vec<char> = Vec::new();
    let mut char_offset = 0usize;

    for (hard_idx, line) in input.split('\n').enumerate() {
        let line_chars = if pure_ascii {
            line.len()
        } else {
            line.chars().filter(|&c| c != '\r').count()
        };
        let cur_in_line = if cur >= char_offset && cur <= char_offset + line_chars {
            Some(cur - char_offset)
        } else {
            None
        };
        push_input_line_wrapped(
            line,
            hard_idx,
            cur_in_line,
            w,
            &mut rows,
            &mut cur_row,
            &mut scratch,
        );
        char_offset += line_chars + 1;
    }

    WrappedInput { rows, cur_row }
}

fn render_wrapped_input_lines(wrapped: &WrappedInput, max_visible: usize) -> Vec<Line<'static>> {
    let total = wrapped.rows.len();
    let mv = max_visible.max(1);
    let start = if total <= mv || wrapped.cur_row < mv {
        0
    } else {
        wrapped.cur_row + 1 - mv
    };
    let end = (start + mv).min(total);

    let mut out = Vec::new();
    for row in wrapped.rows.iter().take(end).skip(start) {
        let prefix = if row.hard_idx == 0 && !row.soft_cont {
            "❯ "
        } else if !row.soft_cont {
            "· "
        } else {
            "  "
        };
        let prefix_color = if row.hard_idx == 0 && !row.soft_cont {
            ACCENT_CYAN
        } else {
            BORDER_MUTED
        };
        let mut spans = vec![Span::styled(
            prefix.to_string(),
            Style::default().fg(prefix_color).add_modifier(Modifier::BOLD),
        )];
        if let Some(cur_col) = row.cursor_col {
            let row_chars: Vec<char> = row.text.chars().collect();
            let c = cur_col.min(row_chars.len().saturating_sub(1));
            let before: String = row_chars[..c].iter().collect();
            let at_cur: String = row_chars
                .get(c)
                .map(|ch| ch.to_string())
                .unwrap_or_else(|| " ".to_string());
            let after: String = if c + 1 < row_chars.len() {
                row_chars[c + 1..].iter().collect()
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
            spans.push(Span::styled(
                row.text.clone(),
                Style::default().fg(Color::White),
            ));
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

fn render_subagent_monitor_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &UiSnapshot<'_>,
    monitor: &SubagentMonitorState,
) {
    let total = state.activity.subagents.len();
    let h = (area.height * 78 / 100).max(12).min(area.height.saturating_sub(2));
    let rect = centered_rect(88, h, area);
    frame.render_widget(Clear, rect);

    let spin = SPINNER_FRAMES[state.spinner_tick % SPINNER_FRAMES.len()];
    let block = Block::default()
        .title(Span::styled(
            format!(" ◆ Pantauan Subagent Live ({total} total) "),
            Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
        ))
        .title_bottom(
            Line::styled(
                " Tab / ←→ pilih · ↑↓ / PgUpPgDn scroll · X hentikan · Esc tutup ",
                Style::default().fg(TEXT_MUTED),
            )
            .alignment(Alignment::Right),
        )
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT_CYAN))
        .padding(Padding::horizontal(1));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if total == 0 {
        frame.render_widget(
            Paragraph::new(vec![
                Line::raw(""),
                Line::styled(
                    "  Belum ada subagent yang berjalan pada giliran/sesi ini.",
                    Style::default().fg(TEXT_SOFT),
                ),
                Line::styled(
                    "  Subagent otomatis tampil di sini saat agen mendelegasikan tugas (`explorer`, `reviewer`, `worker`).",
                    Style::default().fg(TEXT_MUTED),
                ),
            ]),
            inner,
        );
        return;
    }

    let sel_idx = monitor.selected_idx.min(total - 1);
    let sub = &state.activity.subagents[sel_idx];

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(inner);

    // 1. Strip tab daftar subagent + ringkasan status aktif
    let mut tab_spans: Vec<Span<'static>> = Vec::new();
    for (i, s) in state.activity.subagents.iter().enumerate() {
        let icon = if s.done && s.error {
            "✗"
        } else if s.done {
            "✓"
        } else {
            spin
        };
        let label = format!(" {icon} {} [{}] ", format_subagent_tag(s.id), s.role);
        let style = if i == sel_idx {
            Style::default()
                .bg(SURFACE_SELECT)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else if s.done && !s.error {
            Style::default().fg(ACCENT_GREEN)
        } else if s.done && s.error {
            Style::default().fg(ACCENT_RED)
        } else {
            Style::default().fg(TEXT_MUTED)
        };
        tab_spans.push(Span::styled(label, style));
        tab_spans.push(Span::raw(" "));
    }
    let meta_line = Line::from(vec![
        Span::styled("Tugas: ", Style::default().fg(TEXT_MUTED)),
        Span::styled(
            truncate_chars(&sub.task, inner.width.saturating_sub(26) as usize),
            Style::default().fg(Color::White),
        ),
        Span::styled(
            format!(" · r{} · {}", sub.round, sub.status),
            Style::default().fg(if sub.done && sub.error {
                ACCENT_RED
            } else if sub.done {
                ACCENT_GREEN
            } else {
                ACCENT_CYAN
            }),
        ),
    ]);
    let hdr_lines = vec![
        Line::from(tab_spans),
        meta_line,
        Line::styled("─".repeat(inner.width as usize), Style::default().fg(BORDER_MUTED)),
    ];
    frame.render_widget(Paragraph::new(hdr_lines), chunks[0]);

    // 2. Log aktivitas scrollable untuk subagent terpilih
    let mut log_lines: Vec<Line<'static>> = if sub.logs.is_empty() {
        vec![Line::styled(
            format!("{} Menunggu aktivitas… ({})", spin, sub.status),
            Style::default().fg(TEXT_MUTED),
        )]
    } else {
        sub.logs
            .iter()
            .map(|entry| {
                let color = if entry.contains("✗") || entry.contains("gagal") {
                    ACCENT_RED
                } else if entry.contains("✓") {
                    ACCENT_GREEN
                } else if entry.contains("⚙") {
                    ACCENT_AMBER
                } else {
                    TEXT_SOFT
                };
                Line::from(vec![
                    Span::styled(" │ ", Style::default().fg(BORDER_MUTED)),
                    Span::styled(entry.clone(), Style::default().fg(color)),
                ])
            })
            .collect()
    };
    if !sub.done {
        log_lines.push(Line::from(vec![
            Span::styled(format!(" {spin} "), Style::default().fg(ACCENT_CYAN)),
            Span::styled(sub.status.clone(), Style::default().fg(ACCENT_CYAN)),
        ]));
    }
    let w = chunks[1].width.max(1) as usize;
    let total_vis: usize = log_lines
        .iter()
        .map(|l| l.width().max(1).div_ceil(w))
        .sum();
    let max_sc = total_vis.saturating_sub(chunks[1].height as usize) as u16;
    let sc_y = max_sc.saturating_sub(monitor.scroll_from_bottom);
    frame.render_widget(
        Paragraph::new(log_lines)
            .wrap(Wrap { trim: false })
            .scroll((sc_y, 0)),
        chunks[1],
    );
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
