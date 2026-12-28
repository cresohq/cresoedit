//! Accessible, Claude-Code-inspired `ratatui` renderer with Creso branding.

use creso_agents::{AgentPlan, PermissionOptionKind, PermissionRequest, ToolCallStatus};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Borders, Clear, List, ListItem, Paragraph, Wrap};

use super::app::{TranscriptItem, TuiApp};
use crate::prompts::PendingPrompt;
use crate::sanitize::{escape_multiline, sanitize_line};

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

// Uses terminal default foreground for body text so both dark and light terminals stay readable.
const ACCENT: Color = Color::Rgb(92, 210, 200);
const TEXT_PRIMARY: Color = Color::Reset;
const TEXT_SECONDARY: Color = Color::Rgb(150, 158, 174);
const TEXT_MUTED: Color = Color::Rgb(124, 134, 152);
const RULE_COLOR: Color = Color::Rgb(84, 92, 108);
const STATUS_OK: Color = Color::Rgb(76, 178, 118);
const STATUS_WARN: Color = Color::Rgb(220, 162, 62);
const STATUS_ERR: Color = Color::Rgb(224, 88, 104);

/// Draws the entire TUI frame.
pub(crate) fn render(frame: &mut Frame<'_>, app: &TuiApp) {
    let area = frame.area();
    let slash = app.matching_slash_commands();
    let bottom_height = bottom_slot_height(app, area.width, area.height);
    let popup_height = if slash.is_empty() {
        0
    } else {
        u16::try_from(slash.len().min(6) + 2).unwrap_or(8)
    };

    let chunks = Layout::vertical([
        Constraint::Min(4), // Scrollable transcript (includes welcome header)
        Constraint::Length(popup_height), // Optional slash autocomplete popup
        Constraint::Length(1), // Right-aligned status line above composer rule
        Constraint::Length(bottom_height), // Composer (hairline rules) OR approval overlay
        Constraint::Length(1), // Footer mode & hint line
    ])
    .split(area);

    let [
        transcript_area,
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
    ];

    render_transcript(frame, transcript_area, app);
    if !slash.is_empty() {
        render_slash_popup(frame, popup_area, &slash, app.slash_selected);
    }
    render_meta_bar(frame, meta_area, app);
    if let Some(prompt) = app.prompts.front() {
        render_approval_overlay(
            frame,
            bottom_area,
            prompt,
            app.prompt_cursor,
            app.prompt_scroll,
            app.prompts.waiting(),
        );
    } else {
        render_composer(frame, bottom_area, app);
    }
    render_footer(frame, footer_area, app);
}

fn bottom_slot_height(app: &TuiApp, total_width: u16, total_height: u16) -> u16 {
    let max_bottom = total_height.saturating_sub(6).max(5);
    app.prompts.front().map_or_else(
        || {
            let content_width = usize::from(total_width.saturating_sub(2)).max(1);
            let wrapped_rows = wrapped_line_count(&app.composer, content_width).clamp(1, 6);
            u16::try_from(wrapped_rows + 2).unwrap_or(3)
        },
        |prompt| {
            let inner_width = total_width.saturating_sub(2).max(1);
            let lines = match prompt {
                PendingPrompt::Permission(req) => build_permission_lines(req, 0),
                PendingPrompt::Plan(plan) => build_plan_lines(plan),
            };
            let wrapped = lines_wrapped_count(&lines, inner_width);
            u16::try_from(wrapped.saturating_add(2))
                .unwrap_or(18)
                .clamp(7, max_bottom)
        },
    )
}

fn welcome_lines(app: &TuiApp) -> Vec<Line<'static>> {
    let cwd = shorten_home(&app.meta.cwd);
    let version = format!("v{}", creso_core::APP_VERSION);
    let session_info = format!(
        "{} · {} · {}",
        app.meta.provider.display_name(),
        app.meta.model,
        app.meta.profile
    );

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
                "creso ",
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

fn render_transcript(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let mut lines: Vec<Line<'_>> = welcome_lines(app);
    for item in &app.items {
        append_item_lines(&mut lines, item, app.show_thinking, app.spinner_tick);
    }

    // Count wrapped lines so the newest output stays visible when long lines wrap.
    let total_lines = lines_wrapped_count(&lines, area.width.max(1));
    let paragraph = Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false });
    let visible = usize::from(area.height);
    let max_scroll = total_lines.saturating_sub(visible);
    let from_bottom = app.scroll_from_bottom.min(max_scroll);
    let top = max_scroll.saturating_sub(from_bottom);
    let scroll_y = u16::try_from(top).unwrap_or(u16::MAX);

    frame.render_widget(paragraph.scroll((scroll_y, 0)), area);
}

fn append_item_lines<'a>(
    lines: &mut Vec<Line<'a>>,
    item: &'a TranscriptItem,
    show_thinking: bool,
    spinner_tick: usize,
) {
    match item {
        TranscriptItem::User(msg) => {
            lines.push(Line::from(""));
            for (idx, line) in msg.split('\n').enumerate() {
                let prefix = if idx == 0 { "❯ " } else { "  " };
                lines.push(Line::from(vec![
                    Span::styled(
                        prefix,
                        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        line.to_owned(),
                        Style::default()
                            .fg(TEXT_PRIMARY)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));
            }
        }
        TranscriptItem::Assistant(text) => {
            lines.push(Line::from(""));
            for (idx, line) in text.split('\n').enumerate() {
                let prefix = if idx == 0 { "● " } else { "  " };
                lines.push(Line::from(vec![
                    Span::styled(prefix, Style::default().fg(TEXT_PRIMARY)),
                    Span::styled(line.to_owned(), Style::default().fg(TEXT_PRIMARY)),
                ]));
            }
        }
        TranscriptItem::Thinking(text) => {
            if !show_thinking {
                return;
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "  · thinking",
                Style::default()
                    .fg(TEXT_MUTED)
                    .add_modifier(Modifier::ITALIC),
            )));
            for line in text.split('\n') {
                lines.push(Line::from(Span::styled(
                    format!("    {line}"),
                    Style::default().fg(TEXT_MUTED),
                )));
            }
        }
        TranscriptItem::Tool { label, status, .. } => {
            let (icon, color) = match status {
                ToolCallStatus::Pending => ("○", TEXT_MUTED),
                ToolCallStatus::Running => (
                    SPINNER
                        .get(spinner_tick % SPINNER.len())
                        .copied()
                        .unwrap_or("●"),
                    STATUS_WARN,
                ),
                ToolCallStatus::Completed => ("●", STATUS_OK),
                ToolCallStatus::Failed => ("✗", STATUS_ERR),
            };
            lines.push(Line::from(vec![
                Span::styled(format!("{icon} "), Style::default().fg(color)),
                Span::styled(label.clone(), Style::default().fg(TEXT_SECONDARY)),
            ]));
        }
        TranscriptItem::Notice(msg) => {
            lines.push(Line::from(vec![
                Span::styled("  · ", Style::default().fg(TEXT_MUTED)),
                Span::styled(msg.clone(), Style::default().fg(TEXT_SECONDARY)),
            ]));
        }
        TranscriptItem::Error(msg) => {
            lines.push(Line::from(vec![
                Span::styled("✗ ", Style::default().fg(STATUS_ERR)),
                Span::styled(msg.clone(), Style::default().fg(STATUS_ERR)),
            ]));
        }
    }
}

fn render_slash_popup(
    frame: &mut Frame<'_>,
    area: Rect,
    matches: &[(&'static str, &'static str)],
    selected: usize,
) {
    let items: Vec<ListItem<'_>> = matches
        .iter()
        .enumerate()
        .map(|(idx, (cmd, desc))| {
            let cmd_style = if idx == selected {
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(TEXT_PRIMARY)
            };
            let desc_style = if idx == selected {
                Style::default().fg(TEXT_SECONDARY)
            } else {
                Style::default().fg(TEXT_MUTED)
            };
            ListItem::new(Line::from(vec![
                Span::styled(if idx == selected { "› " } else { "  " }, cmd_style),
                Span::styled(format!("{cmd:<12}"), cmd_style),
                Span::styled(*desc, desc_style),
            ]))
        })
        .collect();
    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(RULE_COLOR))
            .title(Span::styled(
                " Commands ",
                Style::default().fg(TEXT_SECONDARY),
            )),
    );
    frame.render_widget(Clear, area);
    frame.render_widget(list, area);
}

fn render_meta_bar(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let (dot, dot_color, status) = app.turn_started_at.map_or_else(
        || {
            if app.connected {
                ("●", STATUS_OK, String::from("ready"))
            } else {
                ("○", STATUS_WARN, String::from("connecting…"))
            }
        },
        |started| {
            let spin = SPINNER
                .get(app.spinner_tick % SPINNER.len())
                .copied()
                .unwrap_or("●");
            (
                spin,
                STATUS_WARN,
                format!("working {}s", started.elapsed().as_secs()),
            )
        },
    );

    let right_text = format!("{dot} {status}  ·  /help ");
    let pad = usize::from(area.width).saturating_sub(right_text.chars().count());
    let line = Line::from(vec![
        Span::raw(" ".repeat(pad)),
        Span::styled(format!("{dot} "), Style::default().fg(dot_color)),
        Span::styled(status, Style::default().fg(TEXT_SECONDARY)),
        Span::styled("  ·  /help ", Style::default().fg(TEXT_MUTED)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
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

    let (row, col) = wrapped_cursor_row_col(&app.composer, app.cursor, content_width);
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
        Paragraph::new(Line::from(Span::styled(
            "Ask anything…  (Alt+Enter or Shift+Enter for newline)",
            Style::default().fg(TEXT_MUTED),
        )))
    } else {
        let text_lines: Vec<Line<'_>> = app
            .composer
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

fn render_approval_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    prompt: &PendingPrompt,
    cursor: usize,
    scroll: usize,
    queued: usize,
) {
    match prompt {
        PendingPrompt::Permission(req) => {
            render_permission_overlay(frame, area, req, cursor, scroll, queued);
        }
        PendingPrompt::Plan(plan) => render_plan_overlay(frame, area, plan, scroll, queued),
    }
}

fn build_permission_lines(req: &PermissionRequest, cursor: usize) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = vec![Line::from(Span::styled(
        sanitize_line(&req.title),
        Style::default()
            .fg(STATUS_WARN)
            .add_modifier(Modifier::BOLD),
    ))];
    if let Some(tool) = req.tool_name.as_deref().filter(|s| !s.is_empty()) {
        lines.push(Line::from(vec![
            Span::styled("tool: ", Style::default().fg(TEXT_MUTED)),
            Span::styled(sanitize_line(tool), Style::default().fg(TEXT_SECONDARY)),
        ]));
    }
    if let Some(server) = req.mcp_server.as_deref().filter(|s| !s.is_empty()) {
        lines.push(Line::from(vec![
            Span::styled("mcp server: ", Style::default().fg(TEXT_MUTED)),
            Span::styled(sanitize_line(server), Style::default().fg(TEXT_SECONDARY)),
        ]));
    }
    if let Some(cmd) = req.command.as_deref().filter(|s| !s.is_empty()) {
        lines.push(Line::from(vec![
            Span::styled("cmd: ", Style::default().fg(TEXT_MUTED)),
            Span::styled(sanitize_line(cmd), Style::default().fg(TEXT_PRIMARY)),
        ]));
    }
    if let Some(path) = &req.file_path {
        lines.push(Line::from(vec![
            Span::styled("path: ", Style::default().fg(TEXT_MUTED)),
            Span::styled(
                sanitize_line(&path.display().to_string()),
                Style::default().fg(TEXT_SECONDARY),
            ),
        ]));
    }
    if req.crosses_sandbox_boundary {
        lines.push(Line::from(Span::styled(
            "warning: crosses sandbox boundary",
            Style::default().fg(STATUS_ERR).add_modifier(Modifier::BOLD),
        )));
    }
    if !req.detail.trim().is_empty() {
        for detail_line in escape_multiline(req.detail.trim()).lines() {
            lines.push(Line::from(Span::styled(
                format!("| {detail_line}"),
                Style::default().fg(TEXT_SECONDARY),
            )));
        }
    }
    for (idx, opt) in req.options.iter().enumerate() {
        let selected = idx == cursor;
        let marker = if selected { "❯ " } else { "  " };
        let color = match opt.kind {
            PermissionOptionKind::AllowOnce | PermissionOptionKind::AllowAlways => STATUS_OK,
            PermissionOptionKind::RejectOnce | PermissionOptionKind::RejectAlways => STATUS_ERR,
        };
        let style = if selected {
            Style::default().fg(color).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(color)
        };
        lines.push(Line::from(Span::styled(
            format!("{marker}[{}] {}", idx + 1, sanitize_line(&opt.label)),
            style,
        )));
    }
    let deny_selected = cursor >= req.options.len();
    let deny_marker = if deny_selected { "❯ " } else { "  " };
    lines.push(Line::from(Span::styled(
        format!("{deny_marker}[n] Deny (default)"),
        if deny_selected {
            Style::default().fg(STATUS_ERR).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(TEXT_MUTED)
        },
    )));
    lines
}

fn build_plan_lines(plan: &AgentPlan) -> Vec<Line<'static>> {
    let title = plan
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| String::from("Plan"), sanitize_line);
    let mut lines: Vec<Line<'static>> = vec![Line::from(Span::styled(
        title,
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    ))];
    if let Some(overview) = plan
        .overview
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        for ov_line in escape_multiline(overview).lines() {
            lines.push(Line::from(Span::styled(
                ov_line.to_owned(),
                Style::default().fg(TEXT_SECONDARY),
            )));
        }
    }
    for line in escape_multiline(plan.plan_markdown.trim()).lines() {
        lines.push(Line::from(Span::styled(
            line.to_owned(),
            Style::default().fg(TEXT_PRIMARY),
        )));
    }
    if plan.phases.is_empty() {
        for todo in &plan.todos {
            lines.push(Line::from(Span::styled(
                format!(
                    "- [{}] {}",
                    todo.status.display_name(),
                    sanitize_line(&todo.content)
                ),
                Style::default().fg(TEXT_MUTED),
            )));
        }
    } else {
        for phase in &plan.phases {
            lines.push(Line::from(Span::styled(
                format!("Phase: {}", sanitize_line(&phase.name)),
                Style::default()
                    .fg(TEXT_SECONDARY)
                    .add_modifier(Modifier::BOLD),
            )));
            for todo in &phase.todos {
                lines.push(Line::from(Span::styled(
                    format!(
                        "  - [{}] {}",
                        todo.status.display_name(),
                        sanitize_line(&todo.content)
                    ),
                    Style::default().fg(TEXT_MUTED),
                )));
            }
        }
    }
    lines
}

fn render_scrollable_card(
    frame: &mut Frame<'_>,
    area: Rect,
    lines: Vec<Line<'static>>,
    scroll: usize,
    border_color: Color,
    base_title: &str,
) {
    let inner_width = area.width.saturating_sub(2).max(1);
    let inner_height = usize::from(area.height.saturating_sub(2));
    let total = lines_wrapped_count(&lines, inner_width);
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let max_scroll = total.saturating_sub(inner_height);
    let clamped = scroll.min(max_scroll);
    let hidden_below = max_scroll.saturating_sub(clamped);
    let title = if hidden_below > 0 {
        format!("{base_title} · ↓ {hidden_below} more (PgUp/PgDn) ")
    } else if clamped > 0 {
        format!("{base_title} · PgUp/PgDn ")
    } else {
        format!("{base_title} ")
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            title,
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        ));
    let scroll_y = u16::try_from(clamped).unwrap_or(u16::MAX);
    frame.render_widget(Clear, area);
    frame.render_widget(paragraph.block(block).scroll((scroll_y, 0)), area);
}

fn render_permission_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    req: &PermissionRequest,
    cursor: usize,
    scroll: usize,
    queued: usize,
) {
    let lines = build_permission_lines(req, cursor);
    let title = if queued > 0 {
        format!(" Approval Required (+{queued} queued) · ↑/↓ Enter · n/Esc deny")
    } else {
        String::from(" Approval Required · ↑/↓ Enter · n/Esc deny")
    };
    render_scrollable_card(frame, area, lines, scroll, STATUS_WARN, &title);
}

fn render_plan_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    plan: &AgentPlan,
    scroll: usize,
    queued: usize,
) {
    let lines = build_plan_lines(plan);
    let title = if queued > 0 {
        format!(" Plan Approval (+{queued} queued) · y accept · n/Esc reject")
    } else {
        String::from(" Plan Approval · y accept · n/Esc reject")
    };
    render_scrollable_card(frame, area, lines, scroll, ACCENT, &title);
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let thinking_state = if app.show_thinking { "on" } else { "off" };
    let (mode_label, mode_color, mode_hint) = if app.skip_permissions {
        (
            "▸ skip-permissions ",
            STATUS_ERR,
            "(auto-approves allow-once; plans ask)",
        )
    } else {
        ("▸ ask mode ", STATUS_WARN, "(every tool asks)")
    };
    let line = Line::from(vec![
        Span::styled(
            mode_label,
            Style::default().fg(mode_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "{mode_hint}  ·  Ctrl+T thinking: {thinking_state}  ·  Esc cancel  ·  Ctrl+C quit"
            ),
            Style::default().fg(TEXT_MUTED),
        ),
    ]);
    frame.render_widget(Paragraph::new(line), area);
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

fn lines_wrapped_count(lines: &[Line<'_>], width: u16) -> usize {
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
