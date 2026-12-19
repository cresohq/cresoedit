//! A subagent block in the chat: the launch, and inside it the calls the subagent made.

use super::formatting::{subagent_heading, tool_call_count};
use super::tools::{tool_disclosure_icon, tool_status_style};
use crate::agent_panel::AgentPanelView;
use crate::agent_panel::AgentSessionRef;
use creso_agents::LocalSessionId;
use creso_agents::{ToolCallInfo, ToolCallStatus, subagent_status};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{
    App, Div, FontWeight, InteractiveElement, ParentElement, Stateful, Styled, div, px,
};

impl AgentPanelView {
    /// Collapsed: one row with the agent, its task, how many calls it made, and its status.
    /// Expanded: the prompt, the subagent's calls, and its answer.
    pub(super) fn render_subagent_block(
        &self,
        session: AgentSessionRef<'_>,
        msg_id: u64,
        index: usize,
        launch: &ToolCallInfo,
        children: &[(usize, &ToolCallInfo)],
        cx: &App,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let key = (msg_id, index);
        let expanded = session.ui.expanded_tool_calls.contains(&key);
        let (title, task) = subagent_heading(launch);
        let block_status = subagent_status(launch, children);
        let (_, status, color) = tool_status_style(block_status, cx);
        // A subagent CresoEdit started on another agent for a delegated subtask.
        let delegated = launch
            .subagent
            .as_ref()
            .is_some_and(|info| info.agent.is_some());
        let count = (!children.is_empty()).then(|| tool_call_count(children.len()));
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
            .child(Icon::new(LucideIcon::Bot).xsmall().text_color(color))
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(title),
            )
            .children(delegated.then(|| delegated_badge(cx)))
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
            .child(div().flex_shrink_0().text_color(color).child(status))
            .child(tool_disclosure_icon(expanded, theme.muted_foreground));

        let disclosure = Button::new("subagent-disclosure")
            .small()
            .ghost()
            .w_full()
            .aria_expanded(expanded)
            .accessibility_label(accessibility)
            .on_click(self.workspace_listener(move |this, _, _, cx| {
                this.update_agent_ui(local_id, cx, |ui| {
                    ui.timeline.hold_position();
                    if !ui.expanded_tool_calls.remove(&key) {
                        ui.expanded_tool_calls.insert(key);
                    }
                });
                cx.notify();
            }))
            .child(header);
        let stop = (delegated && block_status == ToolCallStatus::Running)
            .then(|| self.subagent_stop_button(local_id, launch.call_id.clone()));
        let block = div()
            .id(("subagent", index))
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .child(div().flex_1().min_w_0().child(disclosure))
                    .children(stop),
            );
        if !expanded {
            return block;
        }
        block.child(self.render_subagent_details(session, msg_id, launch, children, cx))
    }

    /// Stops the delegated subagent whose block is `call_id`.
    fn subagent_stop_button(&self, local_id: LocalSessionId, call_id: String) -> Button {
        Button::new("subagent-stop")
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Square).xsmall())
            .tooltip("Stop this subagent")
            .accessibility_label("Stop this subagent")
            .on_click(self.workspace_listener(move |this, _, _, cx| {
                this.stop_delegated_subagent(local_id, &call_id, cx);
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
            details = details.child(self.render_tool_text_panel("Prompt", prompt, px(112.0), cx));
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
            details = details.child(self.render_tool_text_panel("Answer", answer, px(180.0), cx));
        }
        details
    }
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
        .child("Delegated")
}
