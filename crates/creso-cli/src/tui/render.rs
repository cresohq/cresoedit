//! High-contrast, Claude-Code-inspired `ratatui` renderer with a Creso teal-blue palette.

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

// High-contrast palette tuned for dark terminals (distinct from Claude Code's orange).
const ACCENT: Color = Color::Rgb(92, 210, 200); // crisp teal
const TEXT_PRIMARY: Color = Color::Rgb(236, 240, 248); // near-white
const TEXT_SECONDARY: Color = Color::Rgb(186, 194, 210); // light slate
const TEXT_MUTED: Color = Color::Rgb(136, 146, 166); // readable muted gray
const RULE_COLOR: Color = Color::Rgb(74, 82, 98); // subtle horizontal hairline
const STATUS_OK: Color = Color::Rgb(112, 214, 152);
const STATUS_WARN: Color = Color::Rgb(242, 188, 92);
const STATUS_ERR: Color = Color::Rgb(244, 114, 128);

/// Draws the entire TUI frame.
pub(crate) fn render(frame: &mut Frame<'_>, app: &TuiApp) {
    let area = frame.area();
    let slash = app.matching_slash_commands();
    let bottom_height = bottom_slot_height(app, area.height);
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
            app.prompts.waiting(),
        );
    } else {
        render_composer(frame, bottom_area, app);
    }
    render_footer(frame, footer_area, app);
}

fn bottom_slot_height(app: &TuiApp, total_height: u16) -> u16 {
    let max_bottom = total_height.saturating_sub(6).max(5);
    app.prompts.front().map_or_else(
        || {
            let composer_lines = app.composer.split('\n').count().clamp(1, 6);
            // top hairline + input lines + bottom hairline
            u16::try_from(composer_lines + 2).unwrap_or(3)
        },
        |prompt| {
            let desired = match prompt {
                PendingPrompt::Permission(req) => {
                    let lines = 6 + req.options.len() + usize::from(req.command.is_some()) * 2;
                    u16::try_from(lines).unwrap_or(14)
                }
                PendingPrompt::Plan(plan) => {
                    let body_lines = plan.plan_markdown.lines().count().min(14);
                    let todo_lines = plan.todos.len().min(8);
                    u16::try_from(5 + body_lines + todo_lines).unwrap_or(18)
                }
            };
            desired.clamp(7, max_bottom)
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

    let text = Text::from(lines);
    let total_lines = text.lines.len();
    let visible = usize::from(area.height);
    let max_scroll = total_lines.saturating_sub(visible);
    let from_bottom = app.scroll_from_bottom.min(max_scroll);
    let top = max_scroll.saturating_sub(from_bottom);
    let scroll_y = u16::try_from(top).unwrap_or(u16::MAX);

    let paragraph = Paragraph::new(text)
        .wrap(Wrap { trim: false })
        .scroll((scroll_y, 0));
    frame.render_widget(paragraph, area);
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
                let prefix_style = if idx == 0 {
                    Style::default().fg(TEXT_PRIMARY)
                } else {
                    Style::default()
                };
                lines.push(Line::from(vec![
                    Span::styled(prefix, prefix_style),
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
    let right_len = right_text.chars().count();
    let pad = usize::from(area.width).saturating_sub(right_len);
    let line = Line::from(vec![
        Span::raw(" ".repeat(pad)),
        Span::styled(format!("{dot} "), Style::default().fg(dot_color)),
        Span::styled(status, Style::default().fg(TEXT_SECONDARY)),
        Span::styled("  ·  /help ", Style::default().fg(TEXT_MUTED)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn render_composer(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let width = usize::from(area.width);
    let rule = "─".repeat(width);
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

    let prompt_prefix = Span::styled(
        "❯ ",
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    );
    let paragraph = if app.composer.is_empty() {
        Paragraph::new(Line::from(vec![
            prompt_prefix,
            Span::styled(
                "Ask anything…  (Shift+Enter for newline)",
                Style::default().fg(TEXT_MUTED),
            ),
        ]))
    } else {
        let mut text_lines = Vec::new();
        for (idx, part) in app.composer.split('\n').enumerate() {
            let pfx = if idx == 0 {
                Span::styled(
                    "❯ ",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )
            } else {
                Span::raw("  ")
            };
            text_lines.push(Line::from(vec![
                pfx,
                Span::styled(part, Style::default().fg(TEXT_PRIMARY)),
            ]));
        }
        Paragraph::new(text_lines).wrap(Wrap { trim: false })
    };
    frame.render_widget(paragraph, inner);

    if inner.width > 2 && inner.height > 0 {
        let (row, col) = cursor_row_col(&app.composer, app.cursor);
        let cx = inner.x.saturating_add(2 + u16::try_from(col).unwrap_or(0));
        let cy = inner.y.saturating_add(u16::try_from(row).unwrap_or(0));
        if cy < inner.y + inner.height {
            frame.set_cursor_position((cx.min(inner.x + inner.width - 1), cy));
        }
    }
}

fn render_approval_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    prompt: &PendingPrompt,
    cursor: usize,
    queued: usize,
) {
    match prompt {
        PendingPrompt::Permission(req) => {
            render_permission_overlay(frame, area, req, cursor, queued);
        }
        PendingPrompt::Plan(plan) => render_plan_overlay(frame, area, plan, queued),
    }
}

fn render_permission_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    req: &PermissionRequest,
    cursor: usize,
    queued: usize,
) {
    let mut lines: Vec<Line<'_>> = Vec::new();
    lines.push(Line::from(Span::styled(
        sanitize_line(&req.title),
        Style::default()
            .fg(STATUS_WARN)
            .add_modifier(Modifier::BOLD),
    )));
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
        lines.push(Line::from(Span::styled(
            format!("| {}", escape_multiline(req.detail.trim())),
            Style::default().fg(TEXT_SECONDARY),
        )));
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

    let title = if queued > 0 {
        format!(" Approval Required (+{queued} queued) · ↑/↓ Enter · n/Esc deny ")
    } else {
        String::from(" Approval Required · ↑/↓ Enter · n/Esc deny ")
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(STATUS_WARN))
        .title(Span::styled(
            title,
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

fn render_plan_overlay(frame: &mut Frame<'_>, area: Rect, plan: &AgentPlan, queued: usize) {
    let title = plan
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| String::from("Plan"), sanitize_line);
    let mut lines: Vec<Line<'_>> = vec![Line::from(Span::styled(
        title,
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    ))];
    if let Some(overview) = plan
        .overview
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.push(Line::from(Span::styled(
            escape_multiline(overview),
            Style::default().fg(TEXT_SECONDARY),
        )));
    }
    for line in escape_multiline(plan.plan_markdown.trim()).lines().take(12) {
        lines.push(Line::from(Span::styled(
            line.to_owned(),
            Style::default().fg(TEXT_PRIMARY),
        )));
    }
    for todo in plan.todos.iter().take(6) {
        lines.push(Line::from(Span::styled(
            format!(
                "- [{}] {}",
                todo.status.display_name(),
                sanitize_line(&todo.content)
            ),
            Style::default().fg(TEXT_MUTED),
        )));
    }

    let header_title = if queued > 0 {
        format!(" Plan Approval (+{queued} queued) · y accept · n/Esc reject ")
    } else {
        String::from(" Plan Approval · y accept · n/Esc reject ")
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .title(Span::styled(
            header_title,
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let thinking_state = if app.show_thinking { "on" } else { "off" };
    let line = Line::from(vec![
        Span::styled(
            "▸ ask mode ",
            Style::default()
                .fg(STATUS_WARN)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "(every tool asks)  ·  Ctrl+T thinking: {thinking_state}  ·  Esc cancel  ·  Ctrl+C quit"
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

fn cursor_row_col(text: &str, cursor: usize) -> (usize, usize) {
    let slice = text.get(..cursor).unwrap_or(text);
    let row = slice.chars().filter(|&c| c == '\n').count();
    let col = slice
        .rsplit('\n')
        .next()
        .map_or(0, |line| line.chars().count());
    (row, col)
}
