//! Interface TUI — renderer presentasional berbasis `ratatui` (header, riwayat, ActivityPanel,
//! StreamingBlock, ConfirmDialog, ModelPicker, input box, dan footer).

use crate::domain::conversation::message::RenderBlock;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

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

pub struct UiSnapshot<'a> {
    pub version: &'a str,
    pub host: &'a str,
    pub cwd: &'a str,
    pub model: &'a str,
    pub mode: &'a str,
    pub sandbox: bool,
    pub footer_usage: &'a str,
    pub show_notice: bool,
    pub blocks: &'a [RenderBlock],
    pub busy: bool,
    pub spinner_tick: usize,
    pub elapsed_ms: u64,
    pub activity: &'a ActivityState,
    pub confirm_question: Option<&'a str>,
    pub model_picker: Option<&'a ModelPickerState>,
    pub input: &'a str,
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

    // Hitung tinggi dinamis area bawah (notice + activity + input + footer)
    let notice_h: u16 = if state.show_notice { 4 } else { 0 };
    let activity_h: u16 = if state.busy {
        let mut h = 2u16;
        if !state.activity.reasoning.trim().is_empty() && state.activity.live_text.is_empty() {
            let lines = state.activity.reasoning.trim().lines().count().min(5) as u16;
            h += lines + 1;
        }
        if !state.activity.tool_output.trim().is_empty() {
            let lines = state.activity.tool_output.trim_end().lines().count().min(6) as u16;
            h += lines + 2;
        }
        h.min(12)
    } else {
        0
    };
    let input_h: u16 = 5;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(4),
            Constraint::Length(notice_h),
            Constraint::Length(activity_h),
            Constraint::Length(input_h),
        ])
        .split(area);

    render_history(frame, chunks[0], state);

    if state.show_notice && notice_h > 0 {
        render_notice(frame, chunks[1]);
    }
    if state.busy && activity_h > 0 {
        render_activity(frame, chunks[2], state);
    }
    render_input_and_footer(frame, chunks[3], state);

    // Overlay modal (ConfirmDialog atau ModelPicker)
    if let Some(question) = state.confirm_question {
        render_confirm_overlay(frame, area, question);
    } else if let Some(picker) = state.model_picker {
        render_model_picker_overlay(frame, area, picker, state.model);
    }
}

fn render_history(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    let mut lines: Vec<Line<'static>> = Vec::new();

    // Header logo berwarna (gaya Antigravity / Gemini CLI)
    let logo_rows = [
        ("  ██████  ", Color::Rgb(97, 175, 239), format!("agentcli v{}", state.version), true),
        (" ██    ██ ", Color::Rgb(198, 120, 221), format!("{} · {}", state.host, short_model(state.model)), false),
        (" ████████ ", Color::Rgb(152, 195, 121), state.cwd.to_string(), false),
        (" ██    ██ ", Color::Rgb(229, 192, 123), String::new(), false),
        (" ██    ██ ", Color::Rgb(86, 182, 194), String::new(), false),
    ];
    for (art, color, info, bold) in logo_rows {
        let mut spans = vec![Span::styled(art.to_string(), Style::default().fg(color))];
        if !info.is_empty() {
            spans.push(Span::raw("  "));
            let style = if bold {
                Style::default().fg(Color::White).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            spans.push(Span::styled(info, style));
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::raw(""));

    // Riwayat blok percakapan
    for block in state.blocks {
        match block {
            RenderBlock::User { text } => {
                for (i, l) in text.lines().enumerate() {
                    let prefix = if i == 0 { "> " } else { "  " };
                    lines.push(Line::from(vec![
                        Span::styled(prefix.to_string(), Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                        Span::styled(l.to_string(), Style::default().fg(Color::Cyan)),
                    ]));
                }
                lines.push(Line::raw(""));
            }
            RenderBlock::Assistant { text } => {
                for l in text.lines() {
                    lines.push(Line::from(vec![
                        Span::styled("│ ", Style::default().fg(Color::Green)),
                        Span::raw(l.to_string()),
                    ]));
                }
                lines.push(Line::raw(""));
            }
            RenderBlock::Tool {
                name,
                summary,
                result,
                error,
                duration_ms,
            } => {
                let (icon, color) = if *error { ("✗", Color::Red) } else { ("⚙", Color::Yellow) };
                let dur = duration_ms
                    .map(|ms| format!(" ({})", format_duration(ms)))
                    .unwrap_or_default();
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(format!("{icon} {name}"), Style::default().fg(color).add_modifier(Modifier::BOLD)),
                    Span::styled(format!(" {summary}{dur}"), Style::default().fg(Color::DarkGray)),
                ]));
                for l in result.lines().take(8) {
                    lines.push(Line::from(vec![
                        Span::styled("    │ ", Style::default().fg(Color::DarkGray)),
                        Span::styled(l.to_string(), Style::default().fg(Color::Gray)),
                    ]));
                }
                lines.push(Line::raw(""));
            }
        }
    }

    // Streaming live jawaban di bagian bawah riwayat
    if state.busy && !state.activity.live_text.is_empty() {
        let mut live_lines: Vec<&str> = state.activity.live_text.lines().collect();
        if live_lines.is_empty() {
            live_lines.push("");
        }
        let last_idx = live_lines.len() - 1;
        for (i, l) in live_lines.iter().enumerate() {
            let mut spans = vec![
                Span::styled("│ ", Style::default().fg(Color::Green)),
                Span::raw((*l).to_string()),
            ];
            if i == last_idx {
                spans.push(Span::styled("▋", Style::default().fg(Color::Cyan)));
            }
            lines.push(Line::from(spans));
        }
        lines.push(Line::raw(""));
    }

    // Estimasi jumlah baris setelah wrap agar auto-scroll selalu menempel di bawah
    let width = area.width.max(1) as usize;
    let total_visual_lines: usize = lines
        .iter()
        .map(|l| {
            let w = l.width();
            if w == 0 { 1 } else { w.div_ceil(width) }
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

fn render_notice(frame: &mut Frame<'_>, area: Rect) {
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(Color::Yellow))
        .title(Span::styled(" Tips ", Style::default().add_modifier(Modifier::BOLD)));
    let text = Paragraph::new(vec![
        Line::styled(
            " /help bantuan · /model ganti model · /resume sesi · /clear reset · /quit keluar",
            Style::default().fg(Color::DarkGray),
        ),
        Line::styled(" esc to dismiss · pgup/pgdn scroll", Style::default().fg(Color::DarkGray)),
    ])
    .block(block);
    frame.render_widget(text, area);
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

    let mut lines = vec![Line::from(vec![
        Span::styled(format!("{spin} "), Style::default().fg(Color::Cyan)),
        Span::styled(phase.to_string(), Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::styled(format!("{round_str}{time_str}"), Style::default().fg(Color::DarkGray)),
    ])];

    if !state.activity.reasoning.trim().is_empty() && state.activity.live_text.is_empty() {
        let tail: Vec<&str> = state.activity.reasoning.trim().lines().rev().take(5).collect();
        for (i, l) in tail.into_iter().rev().enumerate() {
            let prefix = if i == 0 { "  💭 " } else { "     " };
            lines.push(Line::styled(
                format!("{prefix}{l}"),
                Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
            ));
        }
    }

    if !state.activity.tool_output.trim().is_empty() {
        let tail: Vec<&str> = state.activity.tool_output.trim_end().lines().rev().take(6).collect();
        for l in tail.into_iter().rev() {
            lines.push(Line::from(vec![
                Span::styled("  │ ", Style::default().fg(Color::DarkGray)),
                Span::styled(l.to_string(), Style::default().fg(Color::Gray)),
            ]));
        }
    }

    let para = Paragraph::new(lines).wrap(Wrap { trim: false });
    frame.render_widget(para, area);
}

fn render_input_and_footer(frame: &mut Frame<'_>, area: Rect, state: &UiSnapshot<'_>) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(area);

    let mode_hint = if state.mode == "auto" {
        "auto mode: edits & safe commands auto-approved (shift+tab to cycle)"
    } else {
        "confirm mode: ask before edits & risky commands (shift+tab to cycle)"
    };
    frame.render_widget(
        Paragraph::new(Line::styled(mode_hint, Style::default().fg(Color::DarkGray))),
        rows[0],
    );

    let border_color = if state.busy { Color::DarkGray } else { Color::Cyan };
    let input_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color));
    let input_line = if !state.input.is_empty() {
        Line::from(vec![
            Span::styled("> ", Style::default().fg(Color::Cyan)),
            Span::raw(state.input.to_string()),
            Span::styled(" ", Style::default().bg(Color::White).fg(Color::Black)),
        ])
    } else {
        let placeholder = if state.confirm_question.is_some() || state.model_picker.is_some() {
            "pilih di dialog atas…"
        } else {
            "Type a message…"
        };
        Line::from(vec![
            Span::styled("> ", Style::default().fg(Color::Cyan)),
            Span::styled(placeholder, Style::default().fg(Color::DarkGray)),
        ])
    };
    frame.render_widget(Paragraph::new(input_line).block(input_block), rows[1]);

    // Footer kiri & kanan
    let left = "? /help · /quit atau Ctrl+C keluar";
    let mut right_spans = vec![Span::styled(
        state.mode.to_string(),
        Style::default().fg(if state.mode == "auto" { Color::Green } else { Color::Yellow }),
    )];
    if state.sandbox {
        right_spans.push(Span::styled(" · sandbox", Style::default().fg(Color::Cyan)));
    }
    right_spans.push(Span::styled(
        format!(" · {} · {}", short_model(state.model), state.footer_usage),
        Style::default().fg(Color::DarkGray),
    ));

    let footer_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[2]);
    frame.render_widget(
        Paragraph::new(Line::styled(left, Style::default().fg(Color::DarkGray))),
        footer_cols[0],
    );
    frame.render_widget(
        Paragraph::new(Line::from(right_spans)).alignment(ratatui::layout::Alignment::Right),
        footer_cols[1],
    );
}

fn centered_rect(percent_x: u16, height: u16, area: Rect) -> Rect {
    let h = height.min(area.height.saturating_sub(2)).max(3);
    let y = area.y + area.height.saturating_sub(h) / 2;
    let w = (area.width * percent_x / 100).max(30).min(area.width);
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
        .map(|l| Line::raw(l.to_string()))
        .collect();
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "y / enter = lanjutkan · n / esc = batalkan",
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
    ));
    let block = Block::default()
        .title(Span::styled(" Konfirmasi ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Yellow));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(block), rect);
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

    let rect = centered_rect(80, (visible.len() as u16).max(2) + 6, area);
    frame.render_widget(Clear, rect);

    let mut lines = vec![
        Line::from(vec![
            Span::styled("filter: ", Style::default().fg(Color::DarkGray)),
            Span::raw(if picker.filter.is_empty() {
                "(ketik untuk menyaring atau nomor)".to_string()
            } else {
                picker.filter.clone()
            }),
        ]),
        Line::raw(""),
    ];

    if visible.is_empty() {
        lines.push(Line::styled(
            format!("  (tidak ada yang cocok — enter pakai \"{}\" sebagai ID literal)", picker.filter),
            Style::default().fg(Color::DarkGray),
        ));
    } else {
        for (i, m) in visible.iter().enumerate() {
            let real_idx = start + i;
            let selected = real_idx == idx;
            let marker = if selected { "▸ " } else { "  " };
            let star = if m.as_str() == active_model { " *" } else { "" };
            let style = if selected {
                Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            lines.push(Line::styled(
                format!("{marker}{:>2}. {m}{star}", real_idx + 1),
                style,
            ));
        }
    }

    lines.push(Line::raw(""));
    lines.push(Line::styled(
        format!("↑/↓ geser · enter pilih · esc batal ({} model)", filtered.len()),
        Style::default().fg(Color::DarkGray),
    ));

    let title = format!(" Pilih model (aktif: {}) ", short_model(active_model));
    let block = Block::default()
        .title(Span::styled(title, Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));
    frame.render_widget(Paragraph::new(lines).block(block), rect);
}
