use super::attachments::{inline_token_icons, render_attachment_chip, render_inline_token};
use super::chip_preview_dialog::{
    ChipSource, chip_index, open_chip_preview_from, token_click_listener,
};
use super::formatting::{
    USER_MESSAGE_COLLAPSE_MAX_HEIGHT_PX, message_time, user_message_is_collapsible,
};
use super::markdown::linkify_markdown_urls;
use super::timeline::MarkdownPart;
use super::user_markdown::{UserBodyDisplay, user_body_display};
use crate::agent_panel::AgentPanelView;
use crate::agent_panel::AgentSessionRef;
use crate::agent_panel::chip_preview::has_preview_content;
use crate::agent_panel::file_picker::with_file_menu;
use crate::agent_panel::inline_attachments::{
    MessageBlock, MessageInlinePart, layout_message_with_inline_attachments,
};
use crate::selectable_markdown::{selectable_markdown_state_view, selectable_markdown_view};
use crate::workspace::CresoWorkspace;
use creso_agents::{
    ChatMessage, ChatMessageRole, ContextAttachment, PlanDecision, QueuedPrompt, split_tool_calls,
};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::Textarea,
    text::TextViewState,
};
use gpui_kit::{
    AnyElement, App, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, WeakEntity, div, px,
};

/// The chips a message (or an unsent prompt) owns, so a click can name the chip it hit.
struct ChipOwner<'a> {
    local_id: u64,
    kind: OwnerKind,
    chips: &'a [ContextAttachment],
}

#[derive(Clone, Copy)]
enum OwnerKind {
    Message(u64),
    Prompt(u64),
}

impl<'a> ChipOwner<'a> {
    const fn message(local_id: u64, msg_id: u64, chips: &'a [ContextAttachment]) -> Self {
        Self {
            local_id,
            kind: OwnerKind::Message(msg_id),
            chips,
        }
    }

    const fn prompt(local_id: u64, id: u64, chips: &'a [ContextAttachment]) -> Self {
        Self {
            local_id,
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
        let local_id = owner.local_id;
        div()
            .id(("message-chip-preview", id))
            .cursor_pointer()
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                open_chip_preview_from(this, local_id, &source, window, cx);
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
            &ChipOwner::message(session.state.local_id, msg_id, &msg.context_chips),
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
            card = card.child(self.render_plan_card(session.state.local_id, plan, false, cx));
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
        let local_id = session.state.local_id;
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
                        this.edit_queued_prompt(local_id, id, window, cx);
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
                        this.remove_queued_prompt(local_id, id, window, cx);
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
                &ChipOwner::prompt(local_id, id, &prompt.attachments),
                cx,
            ));
        if !body_blocks.is_empty() {
            let owner = ChipOwner::prompt(local_id, id, &prompt.attachments);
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
        let local_id = session.state.local_id;
        let msg_id = msg.id;
        let is_user = msg.role == ChatMessageRole::User;
        let collapsible = is_user && user_message_is_collapsible(&msg.text);
        let expanded = session.ui.expanded_user_messages.contains(&msg_id);
        let owner = ChipOwner::message(local_id, msg_id, &msg.context_chips);
        let mut body = self.render_message_body(msg_id, is_user, body_blocks, held, &owner, cx);
        if collapsible && !expanded {
            body = body
                .max_h(px(USER_MESSAGE_COLLAPSE_MAX_HEIGHT_PX))
                .overflow_hidden();
        }
        card = card.child(body);
        if collapsible {
            card = card.child(self.render_user_message_expand_toggle(local_id, msg_id, expanded));
        }
        card
    }

    fn render_user_message_expand_toggle(&self, local_id: u64, msg_id: u64, expanded: bool) -> Div {
        let label = if expanded {
            tr!("agents.messages.show_less")
        } else {
            tr!("agents.messages.show_more")
        };
        div().flex().flex_row().justify_end().child(
            Button::new(("toggle-user-msg", (local_id << 20) ^ msg_id))
                .xsmall()
                .ghost()
                .label(label)
                .aria_expanded(expanded)
                .accessibility_label(label)
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    this.update_agent_ui(local_id, cx, |ui| {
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
        let local_id = session.state.local_id;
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
                        local_id,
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
                                this.cancel_sent_prompt_edit(local_id, window, cx);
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
                                this.rewind_agent_prompt(local_id, msg_id, true, window, cx);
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
        let local_id = owner.local_id;
        let theme = cx.theme();
        let fg = theme.foreground;
        let ws = self.workspace.clone();
        if body_blocks.len() == 1
            && let Some(MessageBlock::Markdown(md)) = body_blocks.first()
        {
            let key = (local_id << 20) ^ msg_id;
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
                    let md_key = (local_id << 20) ^ (msg_id << 8) ^ (block_idx as u64);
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

    fn render_chat_message_header(
        &self,
        session: AgentSessionRef<'_>,
        msg: &ChatMessage,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let msg_id = msg.id;
        let is_user = msg.role == ChatMessageRole::User;
        let copied = session.ui.copied_message_id == Some(msg_id);

        let role_label = match msg.role {
            ChatMessageRole::User => tr!("agents.messages.you"),
            ChatMessageRole::Assistant => {
                msg.author_provider(session.state.provider).display_name()
            }
            ChatMessageRole::System => tr!("agents.messages.system"),
        };

        let mut header_right = div().flex().flex_row().items_center().gap_1();
        if session.state.can_rewind(msg) {
            let disabled = session.state.rewinding
                || session.state.run_state.is_busy()
                || session.ui.rewind_edit.is_some();
            header_right = header_right
                .child(
                    Button::new(("rewind-msg", (local_id << 20) ^ msg_id))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Undo2).xsmall())
                        .tooltip(tr!("agents.messages.rewind_to_before_this_message"))
                        .accessibility_label(tr!("agents.messages.rewind_to_before_this_message"))
                        .disabled(disabled)
                        .on_click(self.workspace_listener(move |this, _, window, cx| {
                            this.rewind_agent_prompt(local_id, msg_id, false, window, cx);
                        })),
                )
                .child(
                    Button::new(("edit-sent-msg", (local_id << 20) ^ msg_id))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Pencil).xsmall())
                        .tooltip(tr!("agents.messages.edit_and_resend"))
                        .accessibility_label(tr!("agents.messages.edit_and_resend"))
                        .disabled(disabled)
                        .on_click(self.workspace_listener(move |this, _, window, cx| {
                            this.edit_sent_prompt(local_id, msg_id, window, cx);
                        })),
                );
        }
        if is_user
            && !session.state.is_read_only()
            && !session.state.can_rewind(msg)
            && crate::local_history::turn_edited_files(&session.state.messages, msg_id)
        {
            header_right = header_right.child(self.render_undo_turn_button(session, msg_id));
        }
        if msg.is_streaming {
            header_right = header_right.child(
                div()
                    .text_xs()
                    .text_color(theme.primary)
                    .child(tr!("agents.messages.streaming")),
            );
        }
        header_right = self.append_message_text_actions(header_right, session, msg, copied);

        let time = msg
            .created_at_secs
            .filter(|_| self.state.config.message_times.is_shown())
            .map(|secs| message_time(secs, self.state.config.twelve_hour_clock));
        Self::message_header(role_label, time, is_user, header_right, cx)
    }

    /// Undoes the file changes of this prompt's agent turn (all providers, via local history).
    fn render_undo_turn_button(&self, session: AgentSessionRef<'_>, msg_id: u64) -> Button {
        let local_id = session.state.local_id;
        let running = session.state.run_state.is_busy()
            && session
                .state
                .messages
                .iter()
                .rev()
                .find(|message| message.role == ChatMessageRole::User)
                .is_some_and(|message| message.id == msg_id);
        let history_on =
            self.state.config.undo_changes == crate::agent_panel::config::UndoChanges::Available;
        let label = if history_on {
            tr!("agents.messages.undo_this_messages_file_changes")
        } else {
            tr!("agents.messages.undo_changes_is_unavailable_local")
        };
        Button::new(("undo-turn-files", (local_id << 20) ^ msg_id))
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Undo).xsmall())
            .tooltip(label)
            .accessibility_label(label)
            .disabled(running || !history_on)
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                this.undo_agent_turn_changes(local_id, msg_id, window, cx);
            }))
    }

    fn message_header(
        role_label: &'static str,
        time: Option<String>,
        is_user: bool,
        header_right: Div,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let label = div()
            .text_xs()
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(if is_user {
                theme.primary
            } else {
                theme.foreground
            })
            .child(role_label);
        let time = time.map(|time| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(time)
        });
        let left = div().flex().items_baseline().gap_1p5().child(label);
        let header = div().flex().flex_row().items_center().justify_between();
        header.child(left.children(time)).child(header_right)
    }

    fn append_message_text_actions(
        &self,
        header_right: Div,
        session: AgentSessionRef<'_>,
        msg: &ChatMessage,
        copied: bool,
    ) -> Div {
        if msg.text.is_empty() {
            return header_right;
        }
        let local_id = session.state.local_id;
        let msg_id = msg.id;
        header_right.child(
            Button::new(("copy-msg-btn", (local_id << 20) ^ msg_id))
                .xsmall()
                .ghost()
                .icon(
                    Icon::new(if copied {
                        LucideIcon::Check
                    } else {
                        LucideIcon::Copy
                    })
                    .xsmall(),
                )
                .tooltip(if copied {
                    tr!("agents.shared.copied")
                } else {
                    tr!("agents.messages.copy_message")
                })
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    this.copy_agent_message(local_id, msg_id, cx);
                })),
        )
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
        let local_id = session.state.local_id;
        let msg_id = msg.id;
        let expanded = session.ui.expanded_thoughts.contains(&msg_id);

        let mut box_div = div().flex().flex_col().gap_1().child(
            div()
                .id(("toggle-thoughts", (local_id << 20) ^ msg_id))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .py_0p5()
                .text_xs()
                .text_color(muted)
                .cursor_pointer()
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    this.update_agent_ui(local_id, cx, |ui| {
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
                        let id = ("agent-thought-md", (local_id << 20) ^ msg_id);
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
    ws: &WeakEntity<CresoWorkspace>,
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
