//! Strip above the composer with the subagents that are running right now.
//!
//! Only looks at the chat while the agent works or has background work, so idle chats and chats
//! without subagents pay nothing.

use creso_agents::{ActiveSubagent, AgentRunState, active_subagents};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::ActiveTheme;
use creso_kit::{App, Div, FontWeight, ParentElement, Styled, div, px};

use super::background::{MAX_ROW_CHARS, running_work_strip};
use super::formatting::{active_subagents_heading, subagent_activity, subagent_heading};
use super::subagents::{subagent_accent, subagent_status_badge, subagent_status_style};
use crate::agent_panel::AgentSessionRef;
use crate::agent_panel::session_tab::one_line_capped;

/// Renders the strip, or `None` when no subagent runs.
pub(super) fn render_active_subagents_strip(session: AgentSessionRef<'_>, cx: &App) -> Option<Div> {
    let state = session.state;
    if state.run_state == AgentRunState::Idle && state.background.tasks().is_empty() {
        return None;
    }
    let active = active_subagents(&state.messages);
    if active.is_empty() {
        return None;
    }
    let strip = running_work_strip(
        LucideIcon::Bot,
        active_subagents_heading(active.len()),
        subagent_accent(cx),
    );
    Some(
        strip.children(
            active
                .iter()
                .map(|subagent| active_subagent_row(session, subagent, cx)),
        ),
    )
}

/// `Subagent · Explore  Find the parser · Read Cargo.toml  [Running]`.
fn active_subagent_row(
    session: AgentSessionRef<'_>,
    subagent: &ActiveSubagent<'_>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let block = &subagent.block;
    let (title, task) = subagent_heading(block.launch);
    let activity = subagent_activity(block, &session.state.mcp.server_labels);
    let detail = [task, activity]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let (status, color) = subagent_status_style(block.status(), cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .text_xs()
        .child(
            div()
                .flex_shrink_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(title),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_color(theme.muted_foreground)
                .child(one_line_capped(&detail, MAX_ROW_CHARS)),
        )
        .child(subagent_status_badge(status, color))
}
