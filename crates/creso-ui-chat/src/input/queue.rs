//! Queued prompt editing and automatic dispatch policy.

use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::ChatAction;
use std::collections::HashMap;

use creso_agents::ContextAttachment;
use creso_kit::component::input::TextareaState;
use creso_kit::{AppContext, Entity, Window};

use crate::file_picker::FileMenuView;
use crate::inline_attachments::{
    build_input_content_from_attachments, extract_prompt_with_inline_attachments,
};
use crate::{Chat, ChatContext};

pub(crate) struct QueuedPromptEdit {
    pub(crate) id: u64,
    pub(crate) input: Entity<TextareaState>,
    pub(crate) inline_attachments: HashMap<String, ContextAttachment>,
    header_attachments: Vec<ContextAttachment>,
    pub(crate) file_menu: Entity<FileMenuView>,
}

impl Chat {
    pub(crate) fn edit_queued_prompt(
        &self,
        chat_key: ChatKey,
        id: u64,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let Some(item) = self.agent_session_ref(chat_key, cx).and_then(|session| {
            if session.ui.queue_edit.is_some() || session.state.send_now == Some(id) {
                return None;
            }
            session
                .state
                .prompt_queue
                .iter()
                .find(|item| item.id == id)
                .cloned()
        }) else {
            return;
        };
        let (content, inline_attachments, header_attachments) =
            self.update_agent_state(cx, |agents| {
                build_input_content_from_attachments(
                    &item.text,
                    &item.attachments,
                    &mut agents.inline_attachment_seq,
                )
            });
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 5));
        input.update(cx, |state, cx| {
            state.set_value(content, window, cx);
            state.focus(window, cx);
        });
        let panel = self.panel().downgrade();
        let workspace = cx.handle();
        let file_menu = cx.new(|cx| FileMenuView::new(&input, panel, workspace, window, cx));
        self.update_agent_ui(chat_key, cx, |ui| {
            ui.queue_edit = Some(QueuedPromptEdit {
                id,
                input,
                inline_attachments,
                header_attachments,
                file_menu,
            });
        });
        // It is not sent while it is edited.
        self.hold_queued_prompt(chat_key, Some(id), cx);
        cx.notify();
    }

    pub(crate) fn finish_queued_prompt_edit(
        &mut self,
        chat_key: ChatKey,
        id: u64,
        save: bool,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let extracted = self.agent_session_ref(chat_key, cx).and_then(|session| {
            let edit = session
                .ui
                .queue_edit
                .as_ref()
                .filter(|edit| edit.id == id)?;
            if save {
                let content = edit.input.read(cx).content();
                let (text, attachments) = extract_prompt_with_inline_attachments(
                    &content,
                    &edit.inline_attachments,
                    &edit.header_attachments,
                );
                Some(Some((text, attachments)))
            } else {
                Some(None)
            }
        });
        let Some(maybe_save) = extracted else {
            return;
        };
        if let Some((text, attachments)) = maybe_save {
            if text.is_empty() && attachments.is_empty() {
                self.set_error(tr!("agents.queue.add_a_message_or_keep_a"));
                cx.notify();
                return;
            }
            let action = ChatAction::EditQueued {
                id,
                text,
                attachments,
            };
            cx.act_or_say(chat_key, action);
        }
        // The queue goes on if it waited for this edit.
        self.hold_queued_prompt(chat_key, None, cx);
        self.update_agent_ui(chat_key, cx, |ui| ui.queue_edit = None);
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(crate) fn remove_queued_prompt(
        &self,
        chat_key: ChatKey,
        id: u64,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        cx.act_or_say(chat_key, ChatAction::RemoveQueued { id });
        self.update_agent_ui(chat_key, cx, |ui| {
            ui.queue_edit.take_if(|edit| edit.id == id);
        });
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(crate) fn clear_queued_prompts(
        &self,
        chat_key: ChatKey,
        connecting_prompt_id: Option<u64>,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let keep = connecting_prompt_id;
        cx.act_or_say(chat_key, ChatAction::ClearQueue { keep });
        self.hold_queued_prompt(chat_key, None, cx);
        self.update_agent_ui(chat_key, cx, |ui| ui.queue_edit = None);
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(crate) fn send_queued_prompt_now(
        &self,
        chat_key: ChatKey,
        id: u64,
        cx: &mut ChatContext<'_>,
    ) {
        if self.agent_session_ref(chat_key, cx).is_some_and(|session| {
            session
                .ui
                .queue_edit
                .as_ref()
                .is_some_and(|edit| edit.id == id)
        }) {
            return;
        }
        let action = ChatAction::SendQueued {
            id,
            reject_plan: true,
        };
        cx.act_or_say(chat_key, action);
    }

    /// Sends a queued prompt into the running turn without stopping it.
    pub(crate) fn steer_queued_prompt(&self, chat_key: ChatKey, id: u64, cx: &mut ChatContext<'_>) {
        if self
            .agent_session_ref(chat_key, cx)
            .is_some_and(|session| session.ui.queue_edit.is_some())
        {
            return;
        }
        cx.act_or_say(chat_key, ChatAction::Steer { id });
    }

    /// This window edits the queued prompt `id`, or none any more.
    fn hold_queued_prompt(&self, chat: ChatKey, id: Option<u64>, cx: &mut ChatContext<'_>) {
        let viewer = self.window_id().as_u64();
        cx.act_or_say(chat, ChatAction::HoldQueued { id, viewer });
    }

    /// Holds the queued prompts edited in this window back, or no more. The window holds nothing
    /// back while it shows another project.
    pub(crate) fn hold_edited_prompts(&self, hold: bool, cx: &mut ChatContext<'_>) {
        let ui = &self.agent_state(cx).ui_by_chat;
        let edited = |chat_id: &str| Some(ui.get(chat_id)?.queue_edit.as_ref()?.id);
        let edits: Vec<_> = self.agent_runtime(cx).map_or_default(|project| {
            let chats = project.chats.iter();
            chats
                .filter_map(|chat| Some((chat.chat_key, edited(&chat.chat_id)?)))
                .collect()
        });
        for (chat, id) in edits {
            self.hold_queued_prompt(chat, hold.then_some(id), cx);
        }
    }
}
