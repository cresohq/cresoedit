use super::formatting::{describe_tool_call, summarize_tool_calls};
use crate::agent_panel::AgentSessionUi;
use crate::workspace::CresoWorkspace;
use creso_agents::{ChatMessage, ToolCallInfo, ToolCallStatus};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    tooltip::Tooltip,
};
use gpui_kit::{
    ClipboardItem, Context, Div, FontWeight, Hsla, InteractiveElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};

impl CresoWorkspace {
    pub(super) fn render_tool_calls_group(
        session: &AgentSessionUi,
        msg: &ChatMessage,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let msg_id = msg.id;
        let expanded = session.expanded_tools.contains(&msg_id);
        let grouped = msg.tool_calls.len() > 2;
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
            let (summary, status) = summarize_tool_calls(&msg.tool_calls);
            let (_, _, color) = tool_status_style(status, cx);
            let label = format!("{} tool calls", msg.tool_calls.len());
            group = group.child(
                Button::new("tool-group-disclosure")
                    .small()
                    .ghost()
                    .w_full()
                    .aria_expanded(expanded)
                    .accessibility_label(format!("{label}, {summary}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(session) = this.agents.session_mut(local_id)
                            && !session.expanded_tools.remove(&msg_id)
                        {
                            session.expanded_tools.insert(msg_id);
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .child(
                                Icon::new(LucideIcon::Wrench)
                                    .xsmall()
                                    .text_color(theme.muted_foreground),
                            )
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
        for (index, call) in msg.tool_calls.iter().enumerate() {
            rows = rows.child(Self::render_tool_call_row(session, msg_id, index, call, cx));
        }
        group.child(rows)
    }

    fn render_tool_call_row(
        session: &AgentSessionUi,
        msg_id: u64,
        index: usize,
        call: &ToolCallInfo,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let key = (msg_id, index);
        let title = describe_tool_call(call);
        let (icon, status, color) = tool_status_style(call.status, cx);
        let output = call
            .output
            .as_deref()
            .filter(|text| !text.trim().is_empty());
        let has_details = output.is_some() || !call.touched_files.is_empty();
        let expanded = has_details && session.expanded_tool_calls.contains(&key);
        let mut row = div().id(("tool-call", index)).flex().flex_col().min_w_0();
        let header = div()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .text_xs()
            .child(Icon::new(icon).xsmall().text_color(color))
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
            return row.child(
                header
                    .id("tool-call-summary")
                    .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                    .h_6()
                    .px_2()
                    .child(div().w_3().flex_shrink_0()),
            );
        }

        row = row.child(
            Button::new("tool-call-disclosure")
                .small()
                .ghost()
                .w_full()
                .aria_expanded(expanded)
                .accessibility_label(format!("{title}, {status}"))
                .tooltip(title)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(session) = this.agents.session_mut(local_id)
                        && !session.expanded_tool_calls.remove(&key)
                    {
                        session.expanded_tool_calls.insert(key);
                    }
                    cx.notify();
                }))
                .child(header.child(tool_disclosure_icon(expanded, theme.muted_foreground))),
        );

        if expanded {
            row = row.child(Self::render_tool_call_details(call, output, cx));
        }
        row
    }

    fn render_tool_call_details(
        call: &ToolCallInfo,
        output: Option<&str>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let mut details = div().flex().flex_col().min_w_0().gap_1().px_2().pb_2();
        if let Some(output) = output {
            let copy = output.to_owned();
            details = details.child(
                div()
                    .flex()
                    .flex_col()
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
                            .child("Output")
                            .child(
                                Button::new("copy-tool-output")
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(LucideIcon::Copy).xsmall())
                                    .tooltip("Copy tool output")
                                    .accessibility_label("Copy tool output")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy.clone(),
                                        ));
                                        this.set_info("Copied tool output to clipboard.");
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("tool-output")
                            .max_h(px(180.0))
                            .overflow_y_scroll()
                            .px_2()
                            .pb_2()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.foreground)
                            .child(output.to_owned()),
                    ),
            );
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
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_agent_linked_path(target.clone(), None, window, cx);
                        }))
                }),
            ));
        }
        details
    }
}

fn tool_disclosure_icon(expanded: bool, color: Hsla) -> Icon {
    Icon::new(if expanded {
        LucideIcon::ChevronDown
    } else {
        LucideIcon::ChevronRight
    })
    .xsmall()
    .text_color(color)
}

fn tool_status_style(
    status: ToolCallStatus,
    cx: &Context<'_, CresoWorkspace>,
) -> (LucideIcon, &'static str, Hsla) {
    let theme = cx.theme();
    match status {
        ToolCallStatus::Pending => (LucideIcon::Clock, "Queued", theme.muted_foreground),
        ToolCallStatus::Running => (LucideIcon::LoaderCircle, "Running", theme.primary),
        ToolCallStatus::Completed => (LucideIcon::Check, "Done", theme.success),
        ToolCallStatus::Failed => (LucideIcon::X, "Failed", theme.danger),
    }
}
