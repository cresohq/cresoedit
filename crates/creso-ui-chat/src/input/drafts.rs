//! Messages that could not be sent: they come back into the composer.

use std::collections::HashMap;
use std::path::PathBuf;

use creso_agents::ContextAttachment;
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::ChatAction;
use creso_chats_client::words::ChatError;
use creso_core::FolderMove;
use creso_kit::Window;
use creso_kit::component::input::InputContent;

use crate::dictation_text::with_transcript;
use crate::{AgentPanelState, Chat, ChatContext};

/// What the composer held when a message was sent.
#[derive(Debug)]
pub(crate) struct Draft {
    /// Where it was written.
    pub(crate) project: Option<PathBuf>,
    /// Empty for a chat that had not started.
    pub(crate) chat_id: String,
    pub(crate) content: InputContent,
    pub(crate) inline_attachments: HashMap<String, ContextAttachment>,
    /// The attachments above the text.
    pub(crate) attachments: Vec<ContextAttachment>,
}

/// What the composer held when the window left a project.
#[derive(Debug)]
pub(crate) struct LeftDraft {
    content: InputContent,
    inline_attachments: HashMap<String, ContextAttachment>,
}

impl AgentPanelState {
    /// Adds dictated text to what was written for a project this window left.
    pub(crate) fn add_to_left_draft(&mut self, project: PathBuf, text: &str) {
        let draft = self.left_drafts.entry(project);
        let draft = draft.or_insert_with(|| LeftDraft {
            content: InputContent::new(""),
            inline_attachments: HashMap::new(),
        });
        draft.content = with_transcript(&draft.content, text);
    }

    /// Whether the shown chat has a message that was not sent.
    pub(crate) fn has_unsent(&self) -> bool {
        let chat = self.active_chat_id.as_ref();
        let ui = chat.and_then(|chat| self.ui_by_chat.get(chat));
        ui.is_some_and(|ui| !ui.unsent.is_empty())
    }

    /// Keeps a message that was not sent for the project it was written for, when the window shows
    /// another one. Otherwise it comes back.
    fn keep_for_left_project(&mut self, draft: Draft) -> Option<Draft> {
        if draft.project == self.draft_project {
            return Some(draft);
        }
        let last = draft
            .project
            .as_ref()
            .and_then(|project| self.last_chats.get(project));
        let chat_id = if draft.chat_id.is_empty() {
            last.cloned()
        } else {
            Some(draft.chat_id.clone())
        };
        let Some(chat_id) = chat_id else {
            return Some(draft);
        };
        self.ui_for_chat_mut(&chat_id).unsent.push_back(draft);
        None
    }

    /// The folder of a project was renamed: what belongs to it comes along.
    fn follow_folder_move(&mut self, moved: &FolderMove) {
        fn rebase<V>(map: &mut HashMap<PathBuf, V>, moved: &FolderMove) {
            let entries = std::mem::take(map).into_iter();
            map.extend(entries.map(|(path, value)| (moved.rebase(&path).unwrap_or(path), value)));
        }
        rebase(&mut self.left_drafts, moved);
        rebase(&mut self.last_chats, moved);
        rebase(&mut self.last_started, moved);
        let projects = [&mut self.draft_project, &mut self.dictation_project];
        for project in projects.into_iter().flatten() {
            moved.apply(project);
        }
    }
}

impl Chat {
    /// The folder of a project was renamed: drafts and the last chat come along.
    pub fn follow_folder_move(&self, moved: &FolderMove, cx: &mut ChatContext<'_>) {
        self.update_agent_state(cx, |agents| agents.follow_folder_move(moved));
    }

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
            self.leave_dictation(&previous, cx);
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
    pub(crate) fn take_back_prompt(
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
        let draft = self.update_agent_state(cx, |agents| agents.keep_for_left_project(draft));
        let Some(draft) = draft else {
            cx.notify();
            return;
        };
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
