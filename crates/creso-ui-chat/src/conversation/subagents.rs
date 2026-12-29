//! A subagent card in the chat: the launch, and inside it the calls the subagent made.
//!
//! Cards stand apart from the message's `N tool calls` group, so subagents stay visible.

use super::formatting::{subagent_activity, subagent_heading, tool_call_count};
use super::tools::{tool_disclosure_icon, tool_status_style};
use crate::AgentPanelView;
use crate::AgentSessionRef;
use creso_agents::{SubagentBlock, SubagentStatus, ToolCallInfo, ToolCallStatus};
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::ChatAction;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{
    App, Div, FontWeight, Hsla, InteractiveElement, ParentElement, Stateful, Styled, div, px,
};

/// Accent of subagent cards and the running-subagents strip, apart from tool and status colors.
pub(super) fn subagent_accent(cx: &App) -> Hsla {
    cx.theme().magenta
}

/// Label and color of a subagent's status badge. A stopped or skipped subagent is neutral, not
/// an error.
pub(super) fn subagent_status_style(status: SubagentStatus, cx: &App) -> (&'static str, Hsla) {
    let tool_status = match status {
        SubagentStatus::Stopped => {
            return (tr!("agents.subagents.stopped"), cx.theme().muted_foreground);
        }
        SubagentStatus::Skipped => return (tr!("agents.subagents.skipped"), cx.theme().warning),
        SubagentStatus::Pending => ToolCallStatus::Pending,
        SubagentStatus::Running => ToolCallStatus::Running,
        SubagentStatus::Completed => ToolCallStatus::Completed,
        SubagentStatus::Failed => ToolCallStatus::Failed,
    };
    let (_, label, color) = tool_status_style(tool_status, cx);
    (label, color)
}

/// Small rounded status label: `Running`, `Done`, `Failed`, `Stopped`, `Skipped`.
pub(super) fn subagent_status_badge(status: &'static str, color: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .px_1p5()
        .rounded_sm()
        .bg(color.opacity(0.14))
        .text_color(color)
        .child(status)
}

impl AgentPanelView {
    /// Collapsed: the agent, its task, how many calls it made, its status, and its latest call.
    /// Expanded: the prompt, the subagent's calls, and its answer.
    pub(super) fn render_subagent_block(
        &self,
        session: AgentSessionRef<'_>,
        msg_id: u64,
        block: &SubagentBlock<'_>,
        cx: &App,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let accent = subagent_accent(cx);
        let chat_key = session.state.chat_key;
        let index = block.index;
        let key = (msg_id, index);
        let expanded = session.ui.expanded_tool_calls.contains(&key);
        let (title, task) = subagent_heading(block.launch);
        let block_status = block.status();
        let (status, color) = subagent_status_style(block_status, cx);
        // A subagent CresoEdit started on another agent for a delegated subtask.
        let delegated = block
            .launch
            .subagent
            .as_ref()
            .is_some_and(|info| info.agent.is_some());
        let count = (!block.children.is_empty()).then(|| tool_call_count(block.children.len()));
        let accessibility = [Some(title.clone()), task.clone(), count.clone()]
            .into_iter()
            .flatten()
            .chain([status.to_owned()])
            .collect::<Vec<_>>()
            .join(", ");

        let header = div()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .text_xs()
            .child(Icon::new(LucideIcon::Bot).small().text_color(accent))
            .child(subagent_title(title, delegated, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .children(task),
            )
            .children(count.map(|count| {
                div()
                    .flex_shrink_0()
                    .text_color(theme.muted_foreground)
                    .child(count)
            }))
            .child(subagent_status_badge(status, color))
            .child(tool_disclosure_icon(expanded, theme.muted_foreground));

        let mut content = div().flex().flex_col().w_full().min_w_0().child(header);
        if !expanded
            && let Some(activity) = subagent_activity(block, &session.state.mcp.server_labels)
        {
            content = content.child(subagent_activity_line(activity, cx));
        }

        let card = div()
            .id(("subagent", index))
            .flex()
            .flex_col()
            .min_w_0()
            .rounded_md()
            .border_1()
            .border_color(accent.opacity(0.55))
            .bg(accent.opacity(0.06))
            .p_0p5();
        let disclosure = Button::new("subagent-disclosure")
            .small()
            .ghost()
            .w_full()
            .h_auto()
            .py_1()
            .aria_expanded(expanded)
            .accessibility_label(accessibility)
            .on_click(self.workspace_listener(move |this, _, _, cx| {
                this.update_agent_ui(chat_key, cx, |ui| {
                    ui.timeline.hold_position();
                    if !ui.expanded_tool_calls.remove(&key) {
                        ui.expanded_tool_calls.insert(key);
                    }
                });
                cx.notify();
            }))
            .child(content);
        let stop = (delegated && block_status == SubagentStatus::Running)
            .then(|| self.subagent_stop_button(chat_key, block.launch.call_id.clone()));
        let card = card.child(
            div()
                .flex()
                .items_center()
                .min_w_0()
                .child(div().flex_1().min_w_0().child(disclosure))
                .children(stop),
        );
        if !expanded {
            return card;
        }
        card.child(self.render_subagent_details(session, msg_id, block.launch, &block.children, cx))
    }

    /// Stops the delegated subagent whose block is `call_id`.
    fn subagent_stop_button(&self, chat_key: ChatKey, call_id: String) -> Button {
        Button::new("subagent-stop")
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Square).xsmall())
            .tooltip(tr!("agents.subagents.stop_this_subagent"))
            .accessibility_label(tr!("agents.subagents.stop_this_subagent"))
            .on_click(self.workspace_listener(move |_, _, _, cx| {
                let call_id = call_id.clone();
                cx.act_or_say(chat_key, ChatAction::StopSubagent { call_id });
            }))
    }

    fn render_subagent_details(
        &self,
        session: AgentSessionRef<'_>,
        msg_id: u64,
        launch: &ToolCallInfo,
        children: &[(usize, &ToolCallInfo)],
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let info = launch.subagent.as_ref();
        let mut details = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_1()
            .ml_3()
            .pl_2()
            .pr_2()
            .pb_2()
            .border_l_1()
            .border_color(theme.border);
        if let Some(prompt) = info
            .and_then(|info| info.prompt.as_deref())
            .filter(|text| !text.trim().is_empty())
        {
            details = details.child(self.render_tool_text_panel(
                tr!("agents.subagents.prompt"),
                prompt,
                px(112.0),
                cx,
            ));
        }
        if !children.is_empty() {
            let mut rows = div().flex().flex_col().min_w_0().gap_0p5();
            for (child_index, child) in children {
                rows =
                    rows.child(self.render_tool_call_row(session, msg_id, *child_index, child, cx));
            }
            details = details.child(rows);
        }
        let answer = info
            .and_then(|info| info.answer.as_deref())
            .or(launch.output.as_deref())
            .filter(|text| !text.trim().is_empty());
        if let Some(answer) = answer {
            details = details.child(self.render_tool_text_panel(
                tr!("agents.subagents.answer"),
                answer,
                px(180.0),
                cx,
            ));
        }
        details
    }
}

/// `Subagent · Explore`, with the Delegated badge for a subagent on another agent.
fn subagent_title(title: String, delegated: bool, cx: &App) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(title),
        )
        .children(delegated.then(|| delegated_badge(cx)))
}

/// Second line of a collapsed card: what the subagent did last.
fn subagent_activity_line(activity: String, cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .pl_6()
        .truncate()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(activity)
}

/// Marks a subagent CresoEdit started on another agent for a delegated subtask.
fn delegated_badge(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex_shrink_0()
        .px_1()
        .rounded_sm()
        .bg(theme.secondary)
        .text_color(theme.secondary_foreground)
        .child(tr!("agents.subagents.delegated"))
}
