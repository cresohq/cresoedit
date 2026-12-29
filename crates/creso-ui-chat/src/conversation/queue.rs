mod presentation;

use super::attachments::{inline_token_icons, render_inline_token};
use super::chip_preview_dialog::{ChipSource, token_click_listener};
use super::formatting::format_queue_preview;
use crate::AgentPanelView;
use crate::AgentSessionRef;
use crate::file_picker::with_file_menu;
use crate::input::QueuedPromptEdit;
use creso_agents::{AgentRunState, ContextAttachment, QueuedPrompt};
use creso_chats_client::copy::ChatKey;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    tooltip::Tooltip,
};
use creso_kit::prelude::FluentBuilder as _;
use creso_kit::{
    App, Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};
use creso_ui_shared::actions::shortcut_text;

impl AgentPanelView {
    pub(super) fn render_prompt_queue_strip(
        &self,
        session: AgentSessionRef<'_>,
        connecting_prompt_id: Option<u64>,
        count: usize,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let chat_key = session.state.chat_key;
        let clear = (count > 1).then(|| {
            Button::new(("agent-queue-clear-btn", chat_key.number()))
                .xsmall()
                .ghost()
                .label(tr!("agents.shared.clear"))
                .tooltip(tr!("agents.queue.remove_all_queued_messages"))
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.clear_queued_prompts(chat_key, connecting_prompt_id, window, cx);
                }))
        });
        let dot = div().w(px(5.0)).h(px(5.0)).rounded_full().bg(theme.primary);
        let mut box_div = prompt_strip(dot, tr!("agents.queue.queued", count), clear, cx);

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
        let chat_key = session.state.chat_key;
        let id = item.id;
        let row = prompt_row(cx);
        if let Some(edit) = session.ui.queue_edit.as_ref().filter(|edit| edit.id == id) {
            return self.render_queued_prompt_edit_row(row, chat_key, id, edit, cx);
        }

        let send_label = match session.state.run_state {
            AgentRunState::Working | AgentRunState::WaitingForApproval => {
                tr!("agents.queue.stop_current_turn_and_send_now")
            }
            AgentRunState::Connecting => tr!("agents.queue.send_when_connected"),
            _ => tr!("agents.shared.send_now"),
        };
        let preview = prompt_preview(&item.text, &item.attachments);
        row.flex()
            .items_center()
            .gap_1p5()
            .when(session.state.unasked_prompts.contains(&id), |row| {
                let text = tr!("agents.queue.allows_everything");
                let icon = Icon::new(LucideIcon::TriangleAlert).xsmall();
                row.child(
                    div()
                        .id(("agent-queue-unasked", id))
                        .flex_shrink_0()
                        .text_color(theme.warning)
                        .child(icon)
                        .tooltip(move |window, cx| Tooltip::new(text).build(window, cx)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(theme.foreground)
                    .child(if session.state.send_now == Some(id) {
                        tr!("agents.queue.sending_next", queue_preview = preview)
                    } else {
                        preview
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
                        this.send_queued_prompt_now(chat_key, id, cx);
                    })),
            )
            .when(session.state.offers_steering(), |row| {
                row.child(
                    Button::new(("agent-queue-steer", id))
                        .xsmall()
                        .ghost()
                        .label(tr!("agents.queue.steer"))
                        .tooltip(shortcut_text(tr_template!(
                            "agents.queue.add_to_the_running_turn_without"
                        )))
                        .disabled(!session.state.can_steer() || session.ui.queue_edit.is_some())
                        .on_click(self.workspace_listener(move |this, _, _, cx| {
                            this.steer_queued_prompt(chat_key, id, cx);
                        })),
                )
            })
            .child(
                Button::new(("agent-queue-edit", id))
                    .xsmall()
                    .ghost()
                    .label(tr!("common.edit"))
                    .disabled(session.ui.queue_edit.is_some() || session.state.send_now == Some(id))
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.edit_queued_prompt(chat_key, id, window, cx);
                    })),
            )
            .child(
                Button::new(("agent-queue-remove-btn", id))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Trash).xsmall())
                    .tooltip(tr!("agents.queue.remove_queued_message"))
                    .accessibility_label(tr!("agents.queue.remove_queued_message"))
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.remove_queued_prompt(chat_key, id, window, cx);
                    })),
            )
    }

    fn render_queued_prompt_edit_row(
        &self,
        row: Div,
        chat_key: ChatKey,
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
                        chat_key,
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
                            .label(tr!("common.cancel"))
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                this.finish_queued_prompt_edit(chat_key, id, false, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("agent-queue-edit-save", id))
                            .xsmall()
                            .label(tr!("common.save"))
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                this.finish_queued_prompt_edit(chat_key, id, true, window, cx);
                            })),
                    ),
            )
    }
}

/// The box above the composer that lists waiting messages: `marker` and `title` with a button to
/// remove them all.
pub(super) fn prompt_strip(
    marker: impl IntoElement,
    title: String,
    clear: Option<Button>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    div()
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
                        .child(marker)
                        .child(
                            div()
                                .text_xs()
                                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                                .text_color(theme.muted_foreground)
                                .child(title),
                        ),
                )
                .child(div().flex().items_center().gap_1().children(clear)),
        )
}

/// One message of a [`prompt_strip`].
pub(super) fn prompt_row(cx: &App) -> Div {
    div()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(cx.theme().background.opacity(0.65))
}

/// One line for a waiting message; attachments its text does not show are counted.
pub(super) fn prompt_preview(text: &str, attachments: &[ContextAttachment]) -> String {
    let unseen = attachments
        .iter()
        .filter(|attachment| attachment.inline_range.is_none())
        .count();
    format_queue_preview(text, unseen)
}
