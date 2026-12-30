//! Accessible, Claude-Code-inspired `ratatui` renderer with Creso branding.

use std::fmt::Write as _;
use std::time::Instant;

use creso_agents::AgentRunState;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

use super::app::TuiApp;
use super::overlays::{build_permission_lines, build_plan_lines, render_approval_overlay};
use super::popup;
use crate::chat_settings::ChatMode;
use crate::client::Link;
use crate::prompts::PendingPrompt;
use crate::sanitize::sanitize_line;
use crate::switching::compact_usage_badge;
use crate::wording;

pub(super) const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

// Uses terminal default foreground for body text so both dark and light terminals stay readable.
pub(super) const ACCENT: Color = Color::Rgb(92, 210, 200);
pub(super) const TEXT_PRIMARY: Color = Color::Reset;
pub(super) const TEXT_SECONDARY: Color = Color::Rgb(150, 158, 174);
pub(super) const TEXT_MUTED: Color = Color::Rgb(124, 134, 152);
pub(super) const RULE_COLOR: Color = Color::Rgb(84, 92, 108);
pub(super) const STATUS_OK: Color = Color::Rgb(76, 178, 118);
pub(super) const STATUS_WARN: Color = Color::Rgb(220, 162, 62);
pub(super) const STATUS_ERR: Color = Color::Rgb(224, 88, 104);

/// Draws the entire TUI frame.
pub(crate) fn render(frame: &mut Frame<'_>, app: &mut TuiApp) {
    let area = frame.area();
    let bottom_height = bottom_slot_height(app, area.width, area.height);
    // The transcript keeps four rows, the status line and the footer one each.
    let free = area.height.saturating_sub(bottom_height.saturating_add(6));
    let waiting = waiting_lines(app, area.width);
    let waiting_height = lines_wrapped_count(&waiting, area.width);
    let waiting_height = u16::try_from(waiting_height).unwrap_or(free).min(free);
    let free = free - waiting_height;
    let popup_height = popup::suggestions_height(&app.suggest.list, free);

    let chunks = Layout::vertical([
        Constraint::Min(4), // Scrollable transcript (includes welcome header)
        Constraint::Length(waiting_height), // What waits, when something does
        Constraint::Length(popup_height), // Optional suggestions
        Constraint::Length(1), // Model and status above composer rule
        Constraint::Length(bottom_height), // Composer (hairline rules) OR approval overlay
        Constraint::Length(1), // Footer mode & hint line
    ])
    .split(area);

    let [
        transcript_area,
        waiting_area,
        popup_area,
        meta_area,
        bottom_area,
        footer_area,
    ] = [
        chunks.first().copied().unwrap_or(area),
        chunks.get(1).copied().unwrap_or(area),
        chunks.get(2).copied().unwrap_or(area),
        chunks.get(3).copied().unwrap_or(area),
        chunks.get(4).copied().unwrap_or(area),
        chunks.get(5).copied().unwrap_or(area),
    ];

    render_transcript(frame, transcript_area, app);
    if waiting_height > 0 {
        let waiting = Paragraph::new(waiting).wrap(Wrap { trim: false });
        frame.render_widget(waiting, waiting_area);
    }
    if popup_height > 0 {
        popup::render_suggestions(frame, popup_area, &app.suggest.list);
    } else {
        app.suggest.hide();
    }
    render_meta_bar(frame, meta_area, app);
    if let Some(prompt) = app.client.prompts.front() {
        render_approval_overlay(
            frame,
            bottom_area,
            prompt,
            app.prompt_cursor,
            app.prompt_scroll,
            app.client.prompts.waiting(),
        );
    } else if let Some(picker) = &app.picker {
        popup::render_picker(frame, bottom_area, picker);
    } else if let Some(notice) = &app.usage_limit_notice {
        render_limit_overlay(frame, bottom_area, notice, app.goes_on_after_limit());
    } else {
        render_composer(frame, bottom_area, app);
    }
    frame.render_widget(Paragraph::new(footer_line(app)), footer_area);
}

/// What waits: this program for an older manager, and messages for the running answer.
fn waiting_lines(app: &TuiApp, width: u16) -> Vec<Line<'static>> {
    /// More are only counted; `/queue` lists all of them.
    const SHOWN: usize = 3;
    let muted = Style::default().fg(TEXT_MUTED);
    let mut lines = Vec::new();
    if let Link::Waiting(report) = app.client.link() {
        lines.push(Line::styled(
            format!("  {}", wording::older_works(report)),
            Style::default().fg(STATUS_WARN),
        ));
        lines.push(Line::styled(
            "  You can write already. Ctrl+N stops them and goes on now.",
            muted,
        ));
    }
    let waiting = app.client.waiting();
    let count = waiting.texts.len();
    for text in waiting.texts.iter().take(SHOWN) {
        let line = format!("  ⧗ {}", sanitize_line(text));
        lines.push(Line::styled(cut_to_width(line, width), muted));
    }
    if count > SHOWN {
        let more = count - SHOWN;
        lines.push(Line::styled(format!("  … and {more} more (/queue)"), muted));
    }
    if waiting.is_paused {
        lines.push(Line::styled(
            "  These may have been sent already. /queue send or /queue clear",
            Style::default().fg(STATUS_WARN),
        ));
    }
    lines
}

/// `line` in one row of `width` columns, with `…` where it had to be cut.
fn cut_to_width(line: String, width: u16) -> String {
    let width = usize::from(width);
    if Span::raw(line.as_str()).width() <= width {
        return line;
    }
    let mut cut = String::new();
    let mut used = 1;
    for ch in line.chars() {
        used += Span::raw(ch.to_string()).width();
        if used > width {
            break;
        }
        cut.push(ch);
    }
    cut.push('…');
    cut
}

/// The suggested next message in one row, and the key that inserts it.
fn suggestion_hint(text: &str, width: u16) -> String {
    const KEY: &str = "  (Tab)";
    let words: Vec<&str> = text.split_whitespace().collect();
    let free = width.saturating_sub(u16::try_from(KEY.len()).unwrap_or(0));
    let mut hint = cut_to_width(sanitize_line(&words.join(" ")), free);
    hint.push_str(KEY);
    hint
}

fn bottom_slot_height(app: &TuiApp, total_width: u16, total_height: u16) -> u16 {
    let max_bottom = total_height.saturating_sub(6).max(5);
    if let Some(prompt) = app.client.prompts.front() {
        let inner_width = total_width.saturating_sub(2).max(1);
        let lines = match prompt {
            PendingPrompt::Permission(req) => build_permission_lines(req, 0),
            PendingPrompt::Plan(plan) => build_plan_lines(plan),
        };
        let wrapped = lines_wrapped_count(&lines, inner_width);
        return u16::try_from(wrapped.saturating_add(2))
            .unwrap_or(18)
            .clamp(7, max_bottom);
    }
    if let Some(picker) = &app.picker {
        return popup::picker_height(picker).clamp(5, max_bottom);
    }
    if app.usage_limit_notice.is_some() {
        return 5 + u16::from(app.goes_on_after_limit());
    }
    let content_width = usize::from(total_width.saturating_sub(2)).max(1);
    let wrapped_rows = wrapped_line_count(&app.composer.text, content_width).clamp(1, 6);
    // top hairline + input lines + bottom hairline
    u16::try_from(wrapped_rows + 2).unwrap_or(3)
}

/// The model in use and its effort, as the agent reported them. Before that, the model the
/// session was asked to start with.
fn model_and_effort(app: &TuiApp) -> Option<String> {
    let requested = || app.model.as_deref().map(sanitize_line);
    let model = app.client.settings.model_label().or_else(requested)?;
    Some(match app.client.settings.effort_label() {
        Some(effort) => format!("{model} · {effort}"),
        None => model,
    })
}

fn welcome_lines(app: &TuiApp) -> Vec<Line<'static>> {
    let cwd = shorten_home(&app.folder().display().to_string());
    let version = format!("v{}", creso_core::APP_VERSION);
    let mut session_info = app.client.settings.provider().display_name().to_owned();
    if let Some(model) = model_and_effort(app) {
        let _ = write!(session_info, " · {model}");
    }
    let profile = app.client.profile_label();
    if !profile.is_empty() {
        let _ = write!(session_info, " · {}", sanitize_line(profile));
    }

    // Sculpted Creso "C" mark: peach -> terracotta -> deep crimson gradient.
    let c_top_left = Style::default().fg(Color::Rgb(218, 98, 62));
    let c_top_right = Style::default().fg(Color::Rgb(244, 182, 146));
    let c_mid = Style::default().fg(Color::Rgb(198, 76, 40));
    let c_bot_left = Style::default().fg(Color::Rgb(176, 52, 32));
    let c_bot_right = Style::default().fg(Color::Rgb(132, 26, 22));

    vec![
        Line::from(""),
        Line::from(vec![
            Span::styled("  ▄██", c_top_left),
            Span::styled("██▀  ", c_top_right),
            Span::styled(
                "cresocli ",
                Style::default()
                    .fg(TEXT_PRIMARY)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(version, Style::default().fg(TEXT_MUTED)),
        ]),
        Line::from(vec![
            Span::styled("  ███     ", c_mid),
            Span::styled(session_info, Style::default().fg(TEXT_SECONDARY)),
        ]),
        Line::from(vec![
            Span::styled("  ▀██", c_bot_left),
            Span::styled("██▄  ", c_bot_right),
            Span::styled(cwd, Style::default().fg(TEXT_MUTED)),
        ]),
        Line::from(""),
    ]
}

fn render_transcript(frame: &mut Frame<'_>, area: Rect, app: &mut TuiApp) {
    let header = welcome_lines(app);
    let entries = app
        .view
        .update(&app.items, area.width, app.show_thinking, app.spinner_tick);
    // Who reads further up stays on the same lines while the answer grows or shrinks below.
    if app.scroll_from_bottom > 0 && app.last_width == area.width {
        if entries >= app.last_height {
            app.scroll_from_bottom += entries - app.last_height;
        } else {
            app.scroll_from_bottom = app
                .scroll_from_bottom
                .saturating_sub(app.last_height - entries);
        }
    }
    app.last_height = entries;
    app.last_width = area.width;
    let visible = usize::from(area.height);
    let max_scroll = (header.len() + entries).saturating_sub(visible);
    // Scrolling past the start does not have to be scrolled back.
    app.scroll_from_bottom = app.scroll_from_bottom.min(max_scroll);
    let top = max_scroll - app.scroll_from_bottom;
    let first = top.saturating_sub(header.len());
    let last = (top + visible).saturating_sub(header.len());
    let mut lines: Vec<Line<'_>> = header.into_iter().skip(top).take(visible).collect();
    lines.extend(app.view.lines(first..last));
    frame.render_widget(Paragraph::new(Text::from(lines)), area);
}

fn render_meta_bar(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let spin = SPINNER
        .get(app.spinner_tick % SPINNER.len())
        .copied()
        .unwrap_or("●");
    let (dot, dot_color, status) = match app.client.link() {
        Link::Connecting => ("○", STATUS_WARN, String::from("connecting…")),
        Link::Waiting(_) => ("○", STATUS_WARN, String::from("waiting…")),
        Link::Again => (spin, STATUS_WARN, String::from("reconnecting…")),
        Link::Down => ("✗", STATUS_ERR, String::from("not connected")),
        Link::Up => activity(app, spin),
    };

    let quota = app
        .client
        .chat()
        .and_then(|chat| compact_usage_badge(&chat.usage))
        .map_or_default(|badge| format!("{badge}  ·  "));
    let right_text = format!("{quota}{dot} {status}  ·  /help ");
    let right_len = right_text.chars().count();
    let free = usize::from(area.width).saturating_sub(right_len);
    // Two columns stay empty between both sides.
    let left: String = model_and_effort(app)
        .unwrap_or_default()
        .chars()
        .take(free.saturating_sub(4))
        .collect();
    let left = Span::styled(format!("  {left}"), Style::default().fg(TEXT_SECONDARY));
    let pad = free.saturating_sub(left.width());
    let mut spans = vec![left, Span::raw(" ".repeat(pad))];
    if !quota.is_empty() {
        spans.push(Span::styled(quota, Style::default().fg(TEXT_MUTED)));
    }
    spans.push(Span::styled(
        format!("{dot} "),
        Style::default().fg(dot_color),
    ));
    spans.push(Span::styled(status, Style::default().fg(TEXT_SECONDARY)));
    spans.push(Span::styled("  ·  /help ", Style::default().fg(TEXT_MUTED)));
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// What the agent does.
fn activity(app: &TuiApp, spin: &'static str) -> (&'static str, Color, String) {
    let Some(chat) = app.client.chat() else {
        return ("○", STATUS_WARN, String::from("opening…"));
    };
    let working = |started: Instant| format!("working {}s", started.elapsed().as_secs());
    match (chat.run_state, chat.turn_started_at) {
        (AgentRunState::Connecting, None) => ("○", STATUS_WARN, String::from("connecting…")),
        (AgentRunState::Error, _) => ("✗", STATUS_ERR, String::from("error")),
        (_, started) if app.is_working() => {
            let status = started.map_or_else(|| String::from("working"), working);
            (spin, STATUS_WARN, status)
        }
        _ => ("●", STATUS_OK, String::from("ready")),
    }
}

fn render_composer(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let rule = "─".repeat(usize::from(area.width));
    let rule_color = if app.is_working() {
        STATUS_WARN
    } else {
        RULE_COLOR
    };

    if area.height >= 1 {
        let top = Rect::new(area.x, area.y, area.width, 1);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                rule.as_str(),
                Style::default().fg(rule_color),
            ))),
            top,
        );
    }
    if area.height >= 3 {
        let bottom = Rect::new(area.x, area.y + area.height - 1, area.width, 1);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                rule.as_str(),
                Style::default().fg(rule_color),
            ))),
            bottom,
        );
    }

    let inner_height = area.height.saturating_sub(2).max(1);
    let inner = Rect::new(
        area.x,
        area.y + u16::from(area.height >= 2),
        area.width,
        inner_height,
    );
    let content_width = usize::from(inner.width.saturating_sub(2)).max(1);
    let prefix_width = inner.width.min(2);
    let prefix_area = Rect::new(inner.x, inner.y, prefix_width, inner.height);
    let text_area = Rect::new(
        inner.x.saturating_add(prefix_width),
        inner.y,
        inner.width.saturating_sub(prefix_width),
        inner.height,
    );

    let (row, col) = wrapped_cursor_row_col(&app.composer.text, app.composer.cursor, content_width);
    let visible_rows = usize::from(inner.height);
    let scroll_y = u16::try_from(row.saturating_add(1).saturating_sub(visible_rows)).unwrap_or(0);

    if scroll_y == 0 && prefix_area.height > 0 {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "❯ ",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ))),
            prefix_area,
        );
    }

    let paragraph = if app.composer.is_empty() {
        let hint = app.suggested_message().map_or_else(
            || String::from("Ask anything…  (Alt+Enter or Shift+Enter for newline)"),
            |text| suggestion_hint(text, text_area.width),
        );
        Paragraph::new(Line::styled(hint, Style::default().fg(TEXT_MUTED)))
    } else {
        let text_lines: Vec<Line<'_>> = app
            .composer
            .text
            .split('\n')
            .map(|part| Line::from(Span::styled(part, Style::default().fg(TEXT_PRIMARY))))
            .collect();
        Paragraph::new(text_lines).wrap(Wrap { trim: false })
    };

    if text_area.width > 0 && text_area.height > 0 {
        frame.render_widget(paragraph.scroll((scroll_y, 0)), text_area);
    }

    if inner.width > 2 && inner.height > 0 {
        let visible_row = row.saturating_sub(usize::from(scroll_y));
        let cx = text_area.x.saturating_add(u16::try_from(col).unwrap_or(0));
        let cy = text_area
            .y
            .saturating_add(u16::try_from(visible_row).unwrap_or(0));
        if cy < text_area.y + text_area.height {
            frame.set_cursor_position((cx.min(text_area.x + text_area.width - 1), cy));
        }
    }
}

fn render_limit_overlay(frame: &mut Frame<'_>, area: Rect, notice: &str, goes_on: bool) {
    let mut lines = vec![
        Line::from(Span::styled(
            sanitize_line(notice),
            Style::default()
                .fg(STATUS_WARN)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled(
                "[p] ",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Switch provider (keeps chat context)   ",
                Style::default().fg(TEXT_PRIMARY),
            ),
            Span::styled("[r/Esc] ", Style::default().fg(TEXT_MUTED)),
            Span::styled("Dismiss", Style::default().fg(TEXT_SECONDARY)),
        ]),
    ];
    if goes_on {
        lines.push(Line::from(vec![
            Span::styled("[c] ", Style::default().fg(TEXT_MUTED)),
            Span::styled(
                "Do not go on by itself when the limit is over",
                Style::default().fg(TEXT_SECONDARY),
            ),
        ]));
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(STATUS_WARN))
        .title(Span::styled(
            " Usage Limit Reached ",
            Style::default()
                .fg(STATUS_WARN)
                .add_modifier(Modifier::BOLD),
        ));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

/// The mode that is really active first, so it stays visible in a narrow terminal.
fn footer_line(app: &TuiApp) -> Line<'static> {
    let bold = |color| Style::default().fg(color).add_modifier(Modifier::BOLD);
    let muted = Style::default().fg(TEXT_MUTED);
    let mode = app.client.settings.mode();
    let color = match mode {
        ChatMode::Ask => STATUS_WARN,
        ChatMode::Auto => STATUS_OK,
        ChatMode::Plan => ACCENT,
        ChatMode::FullAuto => STATUS_ERR,
    };
    let mut spans = vec![Span::styled(format!("▸ {}", mode.label()), bold(color))];
    if mode == ChatMode::FullAuto {
        spans.push(Span::styled(" (approves everything)", bold(color)));
    }
    if let Some(next) = app.deferred_mode {
        let next = format!(" → {} after your answer", next.label());
        spans.push(Span::styled(next, bold(TEXT_PRIMARY)));
    } else if let Some(next) = app.client.settings.pending_mode() {
        spans.push(Span::styled(format!(" → {}…", next.label()), muted));
    }
    if app.skip_permissions {
        spans.push(Span::styled("  ·  skip-permissions", bold(STATUS_ERR)));
    }
    let agents_note = if app.active_subagents() > 0 {
        format!("  ·  agents: {}", app.active_subagents())
    } else if app.delegates() {
        String::from("  ·  delegate: on")
    } else {
        String::new()
    };
    let thinking = if app.show_thinking { "on" } else { "off" };
    spans.push(Span::styled(
        format!(
            "  ·  Shift+Tab mode{agents_note}  ·  Ctrl+T thinking: {thinking}  ·  Esc cancel  ·  Ctrl+C quit"
        ),
        muted,
    ));
    Line::from(spans)
}

fn shorten_home(path: &str) -> String {
    if let Some(home) = std::env::var_os("HOME").and_then(|h| h.into_string().ok())
        && let Some(rest) = path.strip_prefix(&home)
    {
        return if rest.is_empty() {
            String::from("~")
        } else {
            format!("~{rest}")
        };
    }
    path.to_owned()
}

pub(super) fn lines_wrapped_count(lines: &[Line<'_>], width: u16) -> usize {
    let w = usize::from(width.max(1));
    lines
        .iter()
        .map(|line| {
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            let mut rows = 1_usize;
            let mut col = 0_usize;
            for word in text.split_inclusive(' ') {
                let len = word.chars().count();
                if col > 0 && col + len > w {
                    rows = rows.saturating_add(1);
                    col = 0;
                }
                if len > w {
                    rows = rows.saturating_add((col + len - 1) / w);
                    col = (col + len) % w;
                } else {
                    col = col.saturating_add(len);
                }
            }
            rows
        })
        .sum()
}

fn wrapped_line_count(text: &str, width: usize) -> usize {
    let w = width.max(1);
    text.split('\n')
        .map(|part| part.chars().count().div_ceil(w).max(1))
        .sum()
}

fn wrapped_cursor_row_col(text: &str, cursor: usize, width: usize) -> (usize, usize) {
    let w = width.max(1);
    let slice = text.get(..cursor).unwrap_or(text);
    let mut row = 0_usize;
    let parts: Vec<&str> = slice.split('\n').collect();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        row = row.saturating_add(part.chars().count().div_ceil(w).max(1));
    }
    let last_len = parts.last().map_or(0, |part| part.chars().count());
    (row.saturating_add(last_len / w), last_len % w)
}
