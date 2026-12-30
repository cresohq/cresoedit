//! Scrollable permission and plan approval overlay widgets.

use creso_agents::{AgentPlan, PermissionOptionKind, PermissionRequest};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

use super::render::{
    ACCENT, STATUS_ERR, STATUS_OK, STATUS_WARN, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    lines_wrapped_count,
};
use crate::prompts::PendingPrompt;
use crate::sanitize::{escape_multiline, sanitize_line};

pub(super) fn render_approval_overlay(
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

pub(super) fn build_permission_lines(req: &PermissionRequest, cursor: usize) -> Vec<Line<'static>> {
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
        let marker = if selected {
            super::glyphs::mark()
        } else {
            "  "
        };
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
    let deny_marker = if deny_selected {
        super::glyphs::mark()
    } else {
        "  "
    };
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

pub(super) fn build_plan_lines(plan: &AgentPlan) -> Vec<Line<'static>> {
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
