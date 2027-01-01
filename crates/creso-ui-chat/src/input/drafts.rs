//! Messages that could not be sent: they come back into the composer.

use std::collections::HashMap;

use creso_agents::ContextAttachment;
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::ChatAction;
use creso_chats_client::words::ChatError;
use creso_kit::Window;
use creso_kit::component::input::InputContent;

use crate::{Chat, ChatContext};

/// What the composer held when a message was sent.
#[derive(Debug)]
pub(crate) struct Draft {
    pub(super) content: InputContent,
    pub(super) inline_attachments: HashMap<String, ContextAttachment>,
    /// The attachments above the text.
    pub(super) attachments: Vec<ContextAttachment>,
}

/// What the composer held when the window left a project.
#[derive(Debug)]
pub(crate) struct LeftDraft {
    content: InputContent,
    inline_attachments: HashMap<String, ContextAttachment>,
}

impl Chat {
    /// Shows the chats of this window's project, which may be another one than before. What the
    /// user was writing stays with the project it was written in. Without one before, it comes
    /// along.
    pub fn show_project_chats(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        let next = self.project_root().map(crate::away::project_key);
        let input = self.agent_state(cx).prompt_input.clone();
        let previous = self.update_agent_state(cx, |agents| {
            std::mem::replace(&mut agents.draft_project, next.clone())
        });
        let moved = previous.filter(|previous| Some(previous) != next.as_ref());
        if let Some(previous) = moved {
            let content = input.read(cx).content();
            let is_empty = input.read(cx).value().is_empty();
            let draft = self.update_agent_state(cx, |agents| {
                let inline_attachments = std::mem::take(&mut agents.inline_attachments);
                agents.expanded_skill_draft = None;
                if !is_empty {
                    let left = LeftDraft {
                        content,
                        inline_attachments,
                    };
                    agents.left_drafts.insert(previous, left);
                }
                let draft = agents.left_drafts.remove(next.as_ref()?)?;
                agents.inline_attachments = draft.inline_attachments;
                Some(draft.content)
            });
            input.update(cx, |input, cx| match draft {
                Some(content) => input.set_value(content, window, cx),
                None => input.set_value("", window, cx),
            });
        }
        self.sync_workspace_chat_store(cx);
    }

    /// Puts a message that was not sent back into the composer, now or once that is free for it.
    pub(super) fn take_back_prompt(
        &mut self,
        chat_key: ChatKey,
        draft: Draft,
        error: &ChatError,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        // The chat itself shows why its agent did not start.
        let chat = self.agent_session(chat_key, cx);
        if chat.is_none_or(|chat| chat.last_error.as_ref() != Some(error)) {
            self.report_error(error.text());
        }
        let chat_id = chat.map(|chat| chat.chat_id.clone());
        // A chat that did not even start leaves its message to the next one.
        let chat_id = chat_id.or_else(|| self.agent_state(cx).active_chat_id.clone());
        if let Some(chat_id) = chat_id {
            self.update_agent_state(cx, |agents| {
                let ui = agents.ui_for_chat_mut(&chat_id);
                ui.unsent.push_back(draft);
            });
            self.restore_draft(window, cx);
        }
        cx.notify();
    }

    /// Puts the oldest message of the shown chat that was not sent into the composer, unless the
    /// user writes something there.
    pub(crate) fn restore_draft(&self, window: &mut Window, cx: &mut ChatContext<'_>) {
        let agents = self.agent_state(cx);
        let input = agents.prompt_input.clone();
        let Some(chat_id) = agents.active_chat_id.clone() else {
            return;
        };
        let ui = agents.ui_by_chat.get(&chat_id);
        let waits = ui.is_some_and(|ui| !ui.unsent.is_empty());
        if !waits || !input.read(cx).value().is_empty() {
            return;
        }
        let draft = self.update_agent_state(cx, |agents| {
            let draft = agents.ui_for_chat_mut(&chat_id).unsent.pop_front()?;
            agents.inline_attachments = draft.inline_attachments;
            Some((draft.content, draft.attachments))
        });
        let Some((content, attachments)) = draft else {
            return;
        };
        input.update(cx, |input, cx| input.set_value(content, window, cx));
        let chat = self.active_agent_session_id(cx);
        let chat = chat.and_then(|chat| self.agent_session(chat, cx));
        if let Some(chat) = chat.filter(|chat| chat.attachments.is_empty())
            && !attachments.is_empty()
        {
            let chat = chat.chat_key;
            cx.act_or_say(chat, ChatAction::SetAttachments { attachments });
        }
    }
}
