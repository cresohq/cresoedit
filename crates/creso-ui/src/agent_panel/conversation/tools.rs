use super::formatting::describe_tool_call;
use crate::agent_panel::AgentSessionUi;
use crate::workspace::CresoWorkspace;
use creso_agents::{ChatMessage, ToolCallStatus};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, px,
};

impl CresoWorkspace {
    /// Renders all tool calls of a message as ONE collapsed disclosure line by default.
    pub(super) fn render_tool_calls_group(
        session: &AgentSessionUi,
        msg: &ChatMessage,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let local_id = session.state.local_id;
        let msg_id = msg.id;
        let expanded = session.expanded_tools.contains(&msg_id);
        let count = msg.tool_calls.len();
        let active_tc = msg
            .tool_calls
            .iter()
            .rev()
            .find(|tc| matches!(tc.status, ToolCallStatus::Running | ToolCallStatus::Pending));

        let dot_color = if active_tc.is_some() {
            theme.primary
        } else if msg
            .tool_calls
            .iter()
            .any(|tc| tc.status == ToolCallStatus::Failed)
        {
            theme.danger
        } else {
            theme.success
        };

        let header_summary = active_tc.map_or_else(
            || {
                let preview: Vec<String> = msg
                    .tool_calls
                    .iter()
                    .take(2)
                    .map(describe_tool_call)
                    .collect();
                let noun = if count == 1 { "action" } else { "actions" };
                let suffix = if count > 2 { ", …" } else { "" };
                format!("{count} {noun} · {}{suffix}", preview.join(", "))
            },
            |running| format!("{} ({count})", describe_tool_call(running)),
        );

        let mut group = div().flex().flex_col().gap_1().child(
            div()
                .id(("toggle-tools", (local_id << 20) ^ msg_id))
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .py_0p5()
                .text_xs()
                .text_color(muted)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(s) = this.agents.session_mut(local_id)
                        && !s.expanded_tools.remove(&msg_id)
                    {
                        s.expanded_tools.insert(msg_id);
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(if expanded {
                        LucideIcon::ChevronDown
                    } else {
                        LucideIcon::ChevronRight
                    })
                    .xsmall(),
                )
                .child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(dot_color))
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(header_summary),
                ),
        );

        if expanded {
            group = group.child(Self::render_expanded_tool_rows(local_id, msg, cx));
        }
        group
    }

    fn render_expanded_tool_rows(local_id: u64, msg: &ChatMessage, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let hover_bg = theme.secondary_hover;

        let mut rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .pl_3()
            .border_l_2()
            .border_color(theme.border);

        for (tc_idx, tc) in msg.tool_calls.iter().enumerate() {
            let status_color = match tc.status {
                ToolCallStatus::Pending | ToolCallStatus::Running => theme.primary,
                ToolCallStatus::Completed => theme.success,
                ToolCallStatus::Failed => theme.danger,
            };
            let mut row = div().flex().flex_col().gap_0p5().py_0p5().child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(status_color))
                    .child(
                        div()
                            .text_xs()
                            .text_color(fg)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(describe_tool_call(tc)),
                    ),
            );

            if !tc.touched_files.is_empty() {
                let mut files_row = div().flex().flex_row().flex_wrap().gap_1().pl_3();
                for (file_idx, file_path) in tc.touched_files.iter().enumerate() {
                    let path_clone = file_path.clone();
                    let label = file_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map_or_else(|| file_path.display().to_string(), ToOwned::to_owned);
                    files_row = files_row.child(
                        div()
                            .id((
                                "tool-file-link",
                                (local_id << 24)
                                    ^ (msg.id << 12)
                                    ^ ((tc_idx as u64) << 4)
                                    ^ (file_idx as u64),
                            ))
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.secondary)
                            .text_xs()
                            .text_color(theme.primary)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_agent_linked_path(path_clone.clone(), None, window, cx);
                            }))
                            .child(label),
                    );
                }
                row = row.child(files_row);
            }

            rows = rows.child(row);
        }
        rows
    }
}
