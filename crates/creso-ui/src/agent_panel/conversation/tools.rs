use super::formatting::{
    describe_mcp_call, describe_tool_call, mcp_arguments_display, shared_mcp_tool,
    summarize_tool_calls, tool_call_count, tool_call_detail, tool_call_output_label,
    tool_call_preview,
};
use crate::agent_panel::AgentPanelView;
use crate::agent_panel::AgentSessionRef;
use creso_agents::{ToolCallInfo, ToolCallStatus};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{
    App, ClipboardItem, Div, FontWeight, Hsla, InteractiveElement, ParentElement, Pixels, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};

impl AgentPanelView {
    /// The message's plain tool calls (subagents render as their own cards). More than two
    /// collapse behind one `N tool calls` row.
    pub(super) fn render_tool_calls_group(
        &self,
        session: AgentSessionRef<'_>,
        msg_id: u64,
        calls: &[(usize, &ToolCallInfo)],
        cx: &App,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let expanded = session.ui.expanded_tools.contains(&msg_id);
        let grouped = calls.len() > 2;
        let mut group = div()
            .id(("tool-calls", msg_id))
            .flex()
            .flex_col()
            .min_w_0()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary.opacity(0.35))
            .p_0p5();

        if grouped {
            let (summary, status) = summarize_tool_calls(calls);
            let (_, _, color) = tool_status_style(status, cx);
            let count = tool_call_count(calls.len());
            let label = match shared_mcp_tool(calls.iter().map(|(_, call)| *call)) {
                Some(mcp) => format!(
                    "{count} · {}",
                    describe_mcp_call(mcp, &session.state.mcp.server_labels)
                ),
                None => count,
            };
            group = group.child(
                Button::new("tool-group-disclosure")
                    .small()
                    .ghost()
                    .w_full()
                    .px_1()
                    .aria_expanded(expanded)
                    .accessibility_label(format!("{label}, {summary}"))
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        this.update_agent_ui(local_id, cx, |ui| {
                            ui.timeline.hold_position();
                            if !ui.expanded_tools.remove(&msg_id) {
                                ui.expanded_tools.insert(msg_id);
                            }
                        });
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(label),
                            )
                            .child(div().flex_shrink_0().text_color(color).child(summary))
                            .child(tool_disclosure_icon(expanded, theme.muted_foreground)),
                    ),
            );
            if !expanded {
                return group;
            }
        }

        let mut rows = div().flex().flex_col().min_w_0().gap_0p5();
        if grouped {
            rows = rows
                .mt_0p5()
                .pt_0p5()
                .border_t_1()
                .border_color(theme.border);
        }
        for &(index, call) in calls {
            rows = rows.child(self.render_tool_call_row(session, msg_id, index, call, cx));
        }
        group.child(rows)
    }

    pub(super) fn render_tool_call_row(
        &self,
        session: AgentSessionRef<'_>,
        msg_id: u64,
        index: usize,
        call: &ToolCallInfo,
        cx: &App,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let key = (msg_id, index);
        let title = tool_call_preview(&describe_tool_call(call, &session.state.mcp.server_labels));
        let description = tool_call_detail(call);
        let arguments = call
            .mcp
            .as_ref()
            .and_then(|mcp| mcp.arguments.as_deref())
            .filter(|text| !text.trim().is_empty());
        let (icon, status, color) = tool_status_style(call.status, cx);
        let output = call
            .output
            .as_deref()
            .filter(|text| !text.trim().is_empty());
        let has_details = description.is_some()
            || arguments.is_some()
            || output.is_some()
            || !call.touched_files.is_empty();
        let expanded = has_details && session.ui.expanded_tool_calls.contains(&key);
        let mut row = div().id(("tool-call", index)).flex().flex_col().min_w_0();
        let header = div()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .text_xs()
            .child(Icon::new(icon).xsmall().text_color(color))
            .children(call.mcp.is_some().then(|| {
                Icon::new(LucideIcon::Plug)
                    .xsmall()
                    .text_color(theme.muted_foreground)
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.foreground)
                    .child(title.clone()),
            )
            .child(div().flex_shrink_0().text_color(color).child(status));

        if !has_details {
            return row.child(header.h_6().px_2().child(div().w_3().flex_shrink_0()));
        }

        row = row.child(
            Button::new("tool-call-disclosure")
                .small()
                .ghost()
                .w_full()
                .aria_expanded(expanded)
                .accessibility_label(format!("{title}, {status}"))
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    this.update_agent_ui(local_id, cx, |ui| {
                        ui.timeline.hold_position();
                        if !ui.expanded_tool_calls.remove(&key) {
                            ui.expanded_tool_calls.insert(key);
                        }
                    });
                    cx.notify();
                }))
                .child(header.child(tool_disclosure_icon(expanded, theme.muted_foreground))),
        );

        if expanded {
            row =
                row.child(self.render_tool_call_details(call, description, arguments, output, cx));
        }
        row
    }

    fn render_tool_call_details(
        &self,
        call: &ToolCallInfo,
        description: Option<(&'static str, &str)>,
        arguments: Option<&str>,
        output: Option<&str>,
        cx: &App,
    ) -> Div {
        let mut details = div().flex().flex_col().min_w_0().gap_1().px_2().pb_2();
        if let Some((label, text)) = description {
            details = details.child(self.render_tool_text_panel(label, text, px(112.0), cx));
        }
        if let Some(arguments) = arguments {
            // Formatted only while the call is expanded.
            let text = mcp_arguments_display(arguments);
            details = details.child(self.render_tool_text_panel(
                tr!("agents.tools.arguments"),
                &text,
                px(112.0),
                cx,
            ));
        }
        if let Some(output) = output {
            let label = tool_call_output_label(call);
            details = details.child(self.render_tool_text_panel(label, output, px(180.0), cx));
        }

        if !call.touched_files.is_empty() {
            details = details.child(div().flex().flex_wrap().gap_1().children(
                call.touched_files.iter().enumerate().map(|(index, path)| {
                    let label = path
                        .file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy();
                    let target = path.clone();
                    Button::new(("tool-file-link", index))
                        .xsmall()
                        .ghost()
                        .max_w_full()
                        .label(label.into_owned())
                        .tooltip(path.display().to_string())
                        .on_click(self.workspace_listener(move |this, _, window, cx| {
                            this.open_agent_linked_path(target.clone(), None, window, cx);
                        }))
                }),
            ));
        }
        details
    }

    pub(super) fn render_tool_text_panel(
        &self,
        label: &'static str,
        text: &str,
        max_height: Pixels,
        cx: &App,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let copy = text.to_owned();
        let copy_label = tr!(
            "agents.tools.copy",
            to_ascii_lowercase = label.to_ascii_lowercase()
        );
        div()
            .id(label)
            .flex()
            .flex_col()
            .min_w_0()
            .rounded_sm()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .pt_0p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(label)
                    .child(
                        Button::new("copy-tool-text")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::Copy).xsmall())
                            .tooltip(copy_label.clone())
                            .accessibility_label(copy_label)
                            .on_click(self.workspace_listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                this.set_info(tr!("agents.tools.copied_to_clipboard", label));
                                cx.notify();
                            })),
                    ),
            )
            .child(
                tool_text_scroller(text.to_owned())
                    .max_h(max_height)
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(theme.foreground),
            )
    }
}

fn tool_text_scroller(text: String) -> Stateful<Div> {
    div()
        .id("tool-text")
        .min_w_0()
        .overflow_y_scroll()
        // GPUI scrolls this element first, then bubbles to this listener.
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .px_2()
        .pb_2()
        .child(text)
}

pub(super) fn tool_disclosure_icon(expanded: bool, color: Hsla) -> Icon {
    Icon::new(if expanded {
        LucideIcon::ChevronDown
    } else {
        LucideIcon::ChevronRight
    })
    .xsmall()
    .text_color(color)
}

pub(super) fn tool_status_style(
    status: ToolCallStatus,
    cx: &App,
) -> (LucideIcon, &'static str, Hsla) {
    let theme = cx.theme();
    match status {
        ToolCallStatus::Pending => (
            LucideIcon::Clock,
            tr!("agents.tools.queued"),
            theme.muted_foreground,
        ),
        ToolCallStatus::Running => (
            LucideIcon::LoaderCircle,
            tr!("agents.tools.running"),
            theme.primary,
        ),
        ToolCallStatus::Completed => (LucideIcon::Check, tr!("common.done"), theme.success),
        ToolCallStatus::Failed => (LucideIcon::X, tr!("agents.tools.failed"), theme.danger),
    }
}
