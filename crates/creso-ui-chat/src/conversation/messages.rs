use super::attachments::{inline_token_icons, render_attachment_chip, render_inline_token};
use super::chip_preview_dialog::{
    ChipSource, chip_index, open_chip_preview_from, token_click_listener,
};
use super::formatting::{USER_MESSAGE_COLLAPSE_MAX_HEIGHT_PX, user_message_is_collapsible};
use super::markdown::linkify_markdown_urls;
use super::timeline::MarkdownPart;
use super::user_markdown::{UserBodyDisplay, user_body_display};
use crate::AgentPanelView;
use crate::AgentSessionRef;
use crate::ChatHandle;
use crate::chip_preview::has_preview_content;
use crate::event_ui::Asking;
use crate::file_picker::with_file_menu;
use crate::inline_attachments::{
    MessageBlock, MessageInlinePart, layout_message_with_inline_attachments,
};
use crate::selectable_markdown::{selectable_markdown_state_view, selectable_markdown_view};
use creso_agents::{
    ChatMessage, ChatMessageRole, ContextAttachment, PlanDecision, QueuedPrompt, split_tool_calls,
};
use creso_chats_client::copy::ChatKey;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::Textarea,
    text::TextViewState,
};
use creso_kit::{
    AnyElement, App, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

/// The chips a message (or an unsent prompt) owns, so a click can name the chip it hit.
struct ChipOwner<'a> {
    chat_key: ChatKey,
    kind: OwnerKind,
    chips: &'a [ContextAttachment],
}

#[derive(Clone, Copy)]
enum OwnerKind {
    Message(u64),
    Prompt(u64),
}

impl<'a> ChipOwner<'a> {
    const fn message(chat_key: ChatKey, msg_id: u64, chips: &'a [ContextAttachment]) -> Self {
        Self {
            chat_key,
            kind: OwnerKind::Message(msg_id),
            chips,
        }
    }

    const fn prompt(chat_key: ChatKey, id: u64, chips: &'a [ContextAttachment]) -> Self {
        Self {
            chat_key,
            kind: OwnerKind::Prompt(id),
            chips,
        }
    }

    /// The source a click on `chip` opens, when the chip has content to show.
    fn source(&self, chip: &ContextAttachment) -> Option<(ChipSource, u64)> {
        if !has_preview_content(chip) {
            return None;
        }
        let index = chip_index(self.chips, chip)?;
        let (owner_id, source) = match self.kind {
            OwnerKind::Message(msg_id) => (msg_id, ChipSource::Message { msg_id, index }),
            OwnerKind::Prompt(id) => (id, ChipSource::Prompt { id, index }),
        };
        Some((source, owner_id.wrapping_mul(256) ^ index as u64))
    }
}

impl AgentPanelView {
    /// `element` as the chip `chip`; it opens the content preview when clicked if it has any.
    fn openable_chip(
        &self,
        chip: &ContextAttachment,
        owner: &ChipOwner<'_>,
        element: Div,
    ) -> AnyElement {
        let Some((source, id)) = owner.source(chip) else {
            return element.into_any_element();
        };
        let chat_key = owner.chat_key;
        div()
            .id(("message-chip-preview", id))
            .cursor_pointer()
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                open_chip_preview_from(this, chat_key, &source, window, cx);
            }))
            .child(element)
            .into_any_element()
    }

    pub(super) fn render_chat_message(
        &self,
        session: AgentSessionRef<'_>,
        msg: &ChatMessage,
        cx: &App,
    ) -> Div {
        let msg_id = msg.id;
        let is_user = msg.role == ChatMessageRole::User;
        let held = session.ui.timeline.markdown_states(msg_id);

        let mut card = if is_user {
            Self::user_message_card(cx)
        } else {
            div().flex().flex_col().gap_1p5().px_1().py_1()
        };

        card = card.child(self.render_chat_message_header(session, msg, cx));

        let (header_chips, body_blocks) =
            layout_message_with_inline_attachments(&msg.text, &msg.context_chips);

        card = card.children(self.render_message_header_chips(
            header_chips,
            &ChipOwner::message(session.state.chat_key, msg_id, &msg.context_chips),
            cx,
        ));

        if !msg.thinking.is_empty() {
            card = card.child(self.render_thinking_block(session, msg, &held, cx));
        }

        if !msg.tool_calls.is_empty() {
            let split = split_tool_calls(&msg.tool_calls);
            if !split.calls.is_empty() {
                card = card.child(self.render_tool_calls_group(session, msg_id, &split.calls, cx));
            }
            for block in &split.subagents {
                card = card.child(self.render_subagent_block(session, msg_id, block, cx));
            }
        }

        if let Some(plan) = &msg.plan
            && plan.decision != PlanDecision::Pending
        {
            // Pending plans use the compact sticky bar above the composer.
            card = card.child(self.render_plan_card(
                &Asking::Open(session.state.chat_key),
                plan,
                false,
                cx,
            ));
        }

        if session
            .ui
            .rewind_edit
            .as_ref()
            .is_some_and(|edit| edit.id == msg_id)
        {
            card = card.child(self.render_sent_prompt_edit(session, msg, cx));
        } else if !body_blocks.is_empty() {
            card = self.append_message_body_card(card, session, msg, body_blocks, &held, cx);
        }

        card
    }

    pub(super) fn render_connecting_prompt(
        &self,
        session: AgentSessionRef<'_>,
        prompt: &QueuedPrompt,
        cx: &App,
    ) -> Div {
        let chat_key = session.state.chat_key;
        let id = prompt.id;
        let actions = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("agents.messages.connecting_to_agent")),
            )
            .child(
                Button::new(("edit-connecting-prompt", id))
                    .xsmall()
                    .ghost()
                    .label(tr!("common.edit"))
                    .disabled(session.ui.queue_edit.is_some() || session.state.send_now == Some(id))
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.edit_queued_prompt(chat_key, id, window, cx);
                    })),
            )
            .child(
                Button::new(("remove-connecting-prompt", id))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Trash).xsmall())
                    .tooltip(tr!("agents.messages.remove_unsent_message"))
                    .accessibility_label(tr!("agents.messages.remove_unsent_message"))
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.remove_queued_prompt(chat_key, id, window, cx);
                    })),
            );
        let (header_chips, body_blocks) =
            layout_message_with_inline_attachments(&prompt.text, &prompt.attachments);
        let mut card = Self::user_message_card(cx)
            .child(Self::message_header(
                tr!("agents.messages.you"),
                None,
                true,
                actions,
                cx,
            ))
            .children(self.render_message_header_chips(
                header_chips,
                &ChipOwner::prompt(chat_key, id, &prompt.attachments),
                cx,
            ));
        if !body_blocks.is_empty() {
            let owner = ChipOwner::prompt(chat_key, id, &prompt.attachments);
            let mut body = self.render_message_body(id, true, body_blocks, &[], &owner, cx);
            if user_message_is_collapsible(&prompt.text) {
                body = body
                    .max_h(px(USER_MESSAGE_COLLAPSE_MAX_HEIGHT_PX))
                    .overflow_hidden();
            }
            card = card.child(body);
        }
        card
    }

    fn user_message_card(cx: &App) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(cx.theme().secondary.opacity(0.65))
    }

    fn render_message_header_chips(
        &self,
        header_chips: Vec<&ContextAttachment>,
        owner: &ChipOwner<'_>,
        cx: &App,
    ) -> Option<Div> {
        if header_chips.is_empty() {
            return None;
        }
        let theme = cx.theme();
        Some(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .items_start()
                .children(header_chips.into_iter().map(|chip| {
                    self.openable_chip(
                        chip,
                        owner,
                        render_attachment_chip(
                            chip,
                            theme.background.opacity(0.7),
                            theme.muted_foreground,
                            false,
                        ),
                    )
                })),
        )
    }

    fn append_message_body_card(
        &self,
        mut card: Div,
        session: AgentSessionRef<'_>,
        msg: &ChatMessage,
        body_blocks: Vec<MessageBlock<'_>>,
        held: &[(MarkdownPart, Entity<TextViewState>)],
        cx: &App,
    ) -> Div {
        let chat_key = session.state.chat_key;
        let msg_id = msg.id;
        let is_user = msg.role == ChatMessageRole::User;
        let collapsible = is_user && user_message_is_collapsible(&msg.text);
        let expanded = session.ui.expanded_user_messages.contains(&msg_id);
        let owner = ChipOwner::message(chat_key, msg_id, &msg.context_chips);
        let mut body = self.render_message_body(msg_id, is_user, body_blocks, held, &owner, cx);
        if collapsible && !expanded {
            body = body
                .max_h(px(USER_MESSAGE_COLLAPSE_MAX_HEIGHT_PX))
                .overflow_hidden();
        }
        card = card.child(body);
        if collapsible {
            card = card.child(self.render_user_message_expand_toggle(chat_key, msg_id, expanded));
        }
        card
    }

    fn render_user_message_expand_toggle(
        &self,
        chat_key: ChatKey,
        msg_id: u64,
        expanded: bool,
    ) -> Div {
        let label = if expanded {
            tr!("agents.messages.show_less")
        } else {
            tr!("agents.messages.show_more")
        };
        div().flex().flex_row().justify_end().child(
            Button::new(("toggle-user-msg", (chat_key.number() << 20) ^ msg_id))
                .xsmall()
                .ghost()
                .label(label)
                .aria_expanded(expanded)
                .accessibility_label(label)
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    this.update_agent_ui(chat_key, cx, |ui| {
                        ui.timeline.hold_position();
                        if !ui.expanded_user_messages.remove(&msg_id) {
                            ui.expanded_user_messages.insert(msg_id);
                        }
                    });
                    cx.notify();
                })),
        )
    }

    fn render_sent_prompt_edit(
        &self,
        session: AgentSessionRef<'_>,
        msg: &ChatMessage,
        cx: &App,
    ) -> Div {
        let msg_id = msg.id;
        let chat_key = session.state.chat_key;
        let Some(edit) = session.ui.rewind_edit.as_ref() else {
            return div();
        };
        let token_icons = inline_token_icons(&edit.inline_attachments);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(with_file_menu(
                &edit.file_menu,
                Textarea::new(&edit.input)
                    .token(move |token, _, _| render_inline_token(token, &token_icons))
                    .on_token_click(token_click_listener(
                        self.workspace.clone(),
                        chat_key,
                        |token_id| ChipSource::RewindEdit { token_id },
                    )),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_1()
                    .child(
                        Button::new(("cancel-sent-edit", msg_id))
                            .xsmall()
                            .ghost()
                            .label(tr!("common.cancel"))
                            .disabled(session.state.rewinding)
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                this.cancel_sent_prompt_edit(chat_key, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("submit-sent-edit", msg_id))
                            .xsmall()
                            .label(tr!("agents.messages.rewind_and_send"))
                            .disabled(
                                session.state.rewinding
                                    || session.state.run_state.is_busy()
                                    || !session.state.can_rewind(msg),
                            )
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                this.rewind_agent_prompt(chat_key, msg_id, true, window, cx);
                            })),
                    ),
            )
    }

    fn render_message_body(
        &self,
        msg_id: u64,
        is_user: bool,
        body_blocks: Vec<MessageBlock<'_>>,
        held: &[(MarkdownPart, Entity<TextViewState>)],
        owner: &ChipOwner<'_>,
        cx: &App,
    ) -> Div {
        let chat_key = owner.chat_key;
        let theme = cx.theme();
        let fg = theme.foreground;
        let ws = self.workspace.clone();
        if body_blocks.len() == 1
            && let Some(MessageBlock::Markdown(md)) = body_blocks.first()
        {
            let key = (chat_key.number() << 20) ^ msg_id;
            return div().text_xs().text_color(fg).child(markdown_block(
                key,
                md,
                is_user,
                &ws,
                held_state(held, 0),
            ));
        }

        let chip_bg = theme.background.opacity(0.7);
        let mut body = div().flex().flex_col().gap_1().text_xs().text_color(fg);
        for (block_idx, block) in body_blocks.into_iter().enumerate() {
            match block {
                MessageBlock::Markdown(md) => {
                    let md_key = (chat_key.number() << 20) ^ (msg_id << 8) ^ (block_idx as u64);
                    let state = held_state(held, block_idx);
                    body = body.child(markdown_block(md_key, md, is_user, &ws, state));
                }
                MessageBlock::InlineLine(parts) => {
                    let mut row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_x_1()
                        .gap_y_0p5();
                    for part in parts {
                        match part {
                            MessageInlinePart::Text(text) => {
                                row = row.child(div().min_w_0().child(text.to_owned()));
                            }
                            MessageInlinePart::Chip(chip) => {
                                row = row.child(self.openable_chip(
                                    chip,
                                    owner,
                                    render_attachment_chip(chip, chip_bg, fg, false),
                                ));
                            }
                        }
                    }
                    body = body.child(row);
                }
            }
        }
        body
    }

    fn render_thinking_block(
        &self,
        session: AgentSessionRef<'_>,
        msg: &ChatMessage,
        held: &[(MarkdownPart, Entity<TextViewState>)],
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let chat_key = session.state.chat_key;
        let msg_id = msg.id;
        let expanded = session.ui.expanded_thoughts.contains(&msg_id);

        let mut box_div = div().flex().flex_col().gap_1().child(
            div()
                .id(("toggle-thoughts", (chat_key.number() << 20) ^ msg_id))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .py_0p5()
                .text_xs()
                .text_color(muted)
                .cursor_pointer()
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    this.update_agent_ui(chat_key, cx, |ui| {
                        ui.timeline.hold_position();
                        if !ui.expanded_thoughts.remove(&msg_id) {
                            ui.expanded_thoughts.insert(msg_id);
                        }
                    });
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
                .child(tr!("agents.messages.thinking")),
        );

        if expanded {
            let ws = &self.workspace;
            let thinking = held
                .iter()
                .find(|(part, _)| *part == MarkdownPart::Thinking)
                .map_or_else(
                    || {
                        let id = ("agent-thought-md", (chat_key.number() << 20) ^ msg_id);
                        selectable_markdown_view(id, msg.thinking.clone(), ws)
                    },
                    |(_, state)| selectable_markdown_state_view(state, ws),
                );
            box_div = box_div.child(
                div()
                    .pl_3()
                    .border_l_2()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(muted)
                    .child(thinking),
            );
        }
        box_div
    }
}

/// A Markdown body block. Own messages whose Markdown would draw nothing (`1.`, `-`, `#`, …) show
/// the typed text instead, so the bubble never looks empty.
fn markdown_block(
    key: u64,
    md: &str,
    is_user: bool,
    ws: &ChatHandle,
    held: Option<&Entity<TextViewState>>,
) -> AnyElement {
    if let Some(state) = held {
        return selectable_markdown_state_view(state, ws).into_any_element();
    }
    if is_user && user_body_display(md) == UserBodyDisplay::Raw {
        return div().min_w_0().child(md.to_owned()).into_any_element();
    }
    selectable_markdown_view(("agent-msg-md", key), linkify_markdown_urls(md), ws)
        .into_any_element()
}

/// The state the timeline holds for body block `index`, if it holds one (long bodies).
fn held_state(
    held: &[(MarkdownPart, Entity<TextViewState>)],
    index: usize,
) -> Option<&Entity<TextViewState>> {
    held.iter()
        .find(|(part, _)| *part == MarkdownPart::Body(index))
        .map(|(_, state)| state)
}
