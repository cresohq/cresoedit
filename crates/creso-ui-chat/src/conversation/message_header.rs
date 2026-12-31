//! The line above a chat message: its author, the time, and what can be done with it.

use creso_chats_client::copy::ChatKey;
use std::sync::Arc;

use creso_agents::{ChatMessage, ChatMessageRole, ToolCallStatus};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{App, Div, InteractiveElement, ParentElement, Styled, div};

use super::formatting::message_time;
use crate::config::ReadAloudButton;
use crate::{AgentPanelView, AgentSessionRef};

impl AgentPanelView {
    pub(super) fn render_chat_message_header(
        &self,
        session: AgentSessionRef<'_>,
        msg: &ChatMessage,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let chat_key = session.state.chat_key;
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
                    Button::new(("rewind-msg", (chat_key.number() << 20) ^ msg_id))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Undo2).xsmall())
                        .tooltip(tr!("agents.messages.rewind_to_before_this_message"))
                        .accessibility_label(tr!("agents.messages.rewind_to_before_this_message"))
                        .disabled(disabled)
                        .on_click(self.workspace_listener(move |this, _, window, cx| {
                            this.rewind_agent_prompt(chat_key, msg_id, false, window, cx);
                        })),
                )
                .child(
                    Button::new(("edit-sent-msg", (chat_key.number() << 20) ^ msg_id))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Pencil).xsmall())
                        .tooltip(tr!("agents.messages.edit_and_resend"))
                        .accessibility_label(tr!("agents.messages.edit_and_resend"))
                        .disabled(disabled)
                        .on_click(self.workspace_listener(move |this, _, window, cx| {
                            this.edit_sent_prompt(chat_key, msg_id, window, cx);
                        })),
                );
        }
        if is_user
            && !session.state.is_read_only()
            && !session.state.can_rewind(msg)
            // The local history is on the other computer.
            && !self.state.is_away()
            && turn_edited_files(&session.state.messages, msg_id)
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
        let chat_key = session.state.chat_key;
        let running = session.state.run_state.is_busy()
            && session
                .state
                .messages
                .iter()
                .rev()
                .find(|message| message.role == ChatMessageRole::User)
                .is_some_and(|message| message.id == msg_id);
        let history_on = self.state.config.undo_changes == crate::config::UndoChanges::Available;
        let label = if history_on {
            tr!("agents.messages.undo_this_messages_file_changes")
        } else {
            tr!("agents.messages.undo_changes_is_unavailable_local")
        };
        Button::new(("undo-turn-files", (chat_key.number() << 20) ^ msg_id))
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Undo).xsmall())
            .tooltip(label)
            .accessibility_label(label)
            .disabled(running || !history_on)
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                this.undo_turn_changes(chat_key, msg_id, window, cx);
            }))
    }

    pub(super) fn message_header(
        role_label: &'static str,
        time: Option<String>,
        is_user: bool,
        header_right: Div,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let label = div()
            .text_xs()
            .font_weight(creso_kit::FontWeight::SEMIBOLD)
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
        mut header_right: Div,
        session: AgentSessionRef<'_>,
        msg: &ChatMessage,
        copied: bool,
    ) -> Div {
        if msg.text.is_empty() {
            return header_right;
        }
        let chat_key = session.state.chat_key;
        let msg_id = msg.id;
        if msg.role == ChatMessageRole::Assistant && !msg.is_streaming {
            let reading_state = session
                .ui
                .reading
                .as_ref()
                .filter(|reading| reading.msg_id == msg_id)
                .map(crate::read_aloud::Reading::is_playing);
            header_right =
                header_right.child(self.render_read_aloud_button(chat_key, msg_id, reading_state));
        }
        header_right.child(
            Button::new(("copy-msg-btn", (chat_key.number() << 20) ^ msg_id))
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
                    this.copy_agent_message(chat_key, msg_id, cx);
                })),
        )
    }

    fn render_read_aloud_button(
        &self,
        chat_key: ChatKey,
        msg_id: u64,
        reading_state: Option<bool>,
    ) -> Button {
        // Keep Pause/Resume available if the setting changes during playback.
        let setup =
            reading_state.is_none() && self.state.config.read_aloud == ReadAloudButton::SetUp;
        let (icon, label) = match reading_state {
            Some(true) => (LucideIcon::Pause, tr!("agents.read_aloud.pause_reading")),
            Some(false) => (LucideIcon::Play, tr!("agents.read_aloud.resume_reading")),
            None if setup => (LucideIcon::Volume2, tr!("agents.read_aloud.set_up_reading")),
            None => (LucideIcon::Volume2, tr!("agents.read_aloud.read_aloud")),
        };
        Button::new(("read-aloud-btn", (chat_key.number() << 20) ^ msg_id))
            .debug_selector(|| String::from("read-aloud-btn"))
            .xsmall()
            .ghost()
            .icon(Icon::new(icon).xsmall())
            .tooltip(label)
            .accessibility_label(label)
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                if setup {
                    this.open_voice_settings(window, cx);
                } else {
                    crate::read_aloud::toggle(this, chat_key, msg_id, window, cx);
                }
            }))
    }
}

/// Whether the turn started by the user prompt `prompt_id` ran file-edit tool calls.
fn turn_edited_files(messages: &[Arc<ChatMessage>], prompt_id: u64) -> bool {
    messages
        .iter()
        .skip_while(|message| message.id != prompt_id)
        .skip(1)
        .take_while(|message| message.role != ChatMessageRole::User)
        .flat_map(|message| &message.tool_calls)
        .any(|call| call.status != ToolCallStatus::Failed && call.is_file_edit())
}

#[cfg(test)]
mod tests;
