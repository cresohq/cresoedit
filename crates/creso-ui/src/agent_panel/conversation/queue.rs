mod presentation;

use super::attachments::{inline_token_icons, render_inline_token};
use super::chip_preview_dialog::{ChipSource, token_click_listener};
use super::formatting::format_queue_preview;
use crate::actions::shortcut_text;
use crate::agent_panel::AgentPanelView;
use crate::agent_panel::AgentSessionRef;
use crate::agent_panel::file_picker::with_file_menu;
use crate::agent_panel::input::QueuedPromptEdit;
use creso_agents::{AgentRunState, QueuedPrompt};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, Div, ParentElement, Styled, div, px};

impl AgentPanelView {
    pub(super) fn render_prompt_queue_strip(
        &self,
        session: AgentSessionRef<'_>,
        connecting_prompt_id: Option<u64>,
        count: usize,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let local_id = session.state.local_id;
        let mut header_actions = div().flex().items_center().gap_1();
        if count > 1 {
            header_actions = header_actions.child(
                Button::new(("agent-queue-clear-btn", local_id))
                    .xsmall()
                    .ghost()
                    .label("Clear")
                    .tooltip("Remove all queued messages")
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.clear_queued_prompts(local_id, connecting_prompt_id, window, cx);
                    })),
            );
        }

        let mut box_div = div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1p5()
            .rounded_md()
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(theme.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(muted)
                                    .child(format!("Queued ({count})")),
                            ),
                    )
                    .child(header_actions),
            );

        for item in session
            .state
            .prompt_queue
            .iter()
            .filter(|item| Some(item.id) != connecting_prompt_id)
        {
            box_div = box_div.child(self.render_queued_prompt_row(session, item, cx));
        }

        box_div
    }

    fn render_queued_prompt_row(
        &self,
        session: AgentSessionRef<'_>,
        item: &QueuedPrompt,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let id = item.id;
        let mut row = div()
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .bg(theme.background.opacity(0.65));
        if let Some(edit) = session.ui.queue_edit.as_ref().filter(|edit| edit.id == id) {
            return self.render_queued_prompt_edit_row(row, local_id, id, edit, cx);
        }

        let send_label = match session.state.run_state {
            AgentRunState::Working | AgentRunState::WaitingForApproval => {
                "Stop current turn and send now"
            }
            AgentRunState::Connecting => "Send when connected",
            _ => "Send now",
        };
        let header_attachment_count = item
            .attachments
            .iter()
            .filter(|att| att.inline_range.is_none())
            .count();
        row = row.flex().items_center().gap_1p5();
        row.child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_xs()
                .text_color(theme.foreground)
                .child(if session.state.send_now == Some(id) {
                    format!(
                        "Sending next · {}",
                        format_queue_preview(&item.text, header_attachment_count)
                    )
                } else {
                    format_queue_preview(&item.text, header_attachment_count)
                }),
        )
        .child(
            Button::new(("agent-queue-send-now", id))
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::ArrowUp).xsmall())
                .tooltip(send_label)
                .accessibility_label(send_label)
                .disabled(session.state.send_now.is_some())
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    this.send_queued_prompt_now(local_id, id, cx);
                })),
        )
        .when(session.state.offers_steering(), |row| {
            row.child(
                Button::new(("agent-queue-steer", id))
                    .xsmall()
                    .ghost()
                    .label("Steer")
                    .tooltip(shortcut_text(
                        "Add to the running turn without stopping it ({steer_agent_prompt})",
                    ))
                    .disabled(!session.state.can_steer() || session.ui.queue_edit.is_some())
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        this.steer_queued_prompt(local_id, id, cx);
                    })),
            )
        })
        .child(
            Button::new(("agent-queue-edit", id))
                .xsmall()
                .ghost()
                .label("Edit")
                .disabled(session.ui.queue_edit.is_some() || session.state.send_now == Some(id))
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.edit_queued_prompt(local_id, id, window, cx);
                })),
        )
        .child(
            Button::new(("agent-queue-remove-btn", id))
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::Trash).xsmall())
                .tooltip("Remove queued message")
                .accessibility_label("Remove queued message")
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.remove_queued_prompt(local_id, id, window, cx);
                })),
        )
    }

    fn render_queued_prompt_edit_row(
        &self,
        row: Div,
        local_id: u64,
        id: u64,
        edit: &QueuedPromptEdit,
        cx: &Context<'_, Self>,
    ) -> Div {
        let token_icons = inline_token_icons(&edit.inline_attachments);
        row.flex()
            .flex_col()
            .gap_1()
            .child(with_file_menu(
                &edit.file_menu,
                self.agent_textarea(&edit.input)
                    .token(move |token, _, _| render_inline_token(token, &token_icons))
                    .on_token_click(token_click_listener(
                        self.workspace.clone(),
                        local_id,
                        |token_id| ChipSource::QueueEdit { token_id },
                    )),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_1()
                    .child(
                        Button::new(("agent-queue-edit-cancel", id))
                            .xsmall()
                            .ghost()
                            .label("Cancel")
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                this.finish_queued_prompt_edit(local_id, id, false, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("agent-queue-edit-save", id))
                            .xsmall()
                            .label("Save")
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                this.finish_queued_prompt_edit(local_id, id, true, window, cx);
                            })),
                    ),
            )
    }
}
