//! Hooks that fill the agent chats for the scenarios of every platform (`perf_harness`).

use creso_kit::component::text::TextViewState;
use std::collections::HashMap;
use std::path::Path;

use creso_chats_client::copy::ChatKey;
use creso_chats_client::words::ChatError;
use creso_kit::component::input::InputContent;
use creso_kit::{App, Context, WeakEntity, Window};
use creso_ui_agents::test_support;

use super::AgentPanelView;
use crate::input::drafts::Draft;
use crate::{Chat, ChatContext};

/// What a computer or a microphone would do, which the scenarios do not have.
impl Chat {
    /// The message `text`, written for `chat` of `project`, could not be sent.
    pub fn refuse_prompt_for_perf(
        &mut self,
        project: &Path,
        chat: (ChatKey, &str),
        text: &str,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let draft = Draft {
            project: Some(project.to_path_buf()),
            chat_id: chat.1.to_owned(),
            content: InputContent::new(text.to_owned()),
            inline_attachments: HashMap::new(),
            attachments: Vec::new(),
        };
        self.take_back_prompt(chat.0, draft, &ChatError::ComputerNotReachable, window, cx);
    }

    /// The running dictation was begun in `project`, which the window left.
    pub fn dictate_for_perf(&self, project: &Path, cx: &mut ChatContext<'_>) {
        self.update_agent_state(cx, |agents| {
            agents.dictation_project = Some(project.to_path_buf());
        });
    }
}

impl AgentPanelView {
    /// Adds `count` idle, disconnected chats to this window's project, with the first selected.
    /// They are there once everything that runs has finished.
    ///
    /// Returns `false` when the panel is not attached to a project or no provider is enabled.
    pub fn add_idle_chats_for_perf(&mut self, count: usize, cx: &mut Context<'_, Self>) -> bool {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return false;
        };
        let Some(provider) = self.state.profiles.enabled_providers().next() else {
            return false;
        };
        self.state.active_chat_id = test_support::add_idle_chats(&cwd, provider, count, cx);
        cx.notify();
        true
    }

    /// Appends `count` replies to every chat of this window's project: the first names the
    /// chat, the others are long filler.
    pub fn add_replies_to_chats_for_perf(&self, count: usize, cx: &mut Context<'_, Self>) {
        self.add_filler_to_chats_for_perf(count, &"Filler line of a long reply.\n".repeat(20), cx);
    }

    /// Looks as if a reply of `chat_id` were read aloud, without any sound. `None` ends that.
    pub fn read_aloud_for_perf(&mut self, chat_id: Option<&str>, cx: &mut Context<'_, Self>) {
        for ui in self.state.ui_by_chat.values_mut() {
            ui.reading = None;
        }
        if let Some(chat_id) = chat_id {
            let (reading, ..) = crate::read_aloud::Reading::start_active(0, true, false, 0);
            self.state.ui_for_chat_mut(chat_id).reading = Some(reading);
        }
        cx.notify();
    }

    /// Like [`Self::add_replies_to_chats_for_perf`] with replies too long to be parsed in the
    /// frame that draws them, so the timeline holds their Markdown.
    pub fn add_long_replies_for_perf(&self, count: usize, cx: &mut Context<'_, Self>) {
        let section = "A paragraph of a long reply.\n\n```rust\nfn step() {}\n```\n\n| a | b |\n\
                       |---|---|\n| 1 | 2 |\n\n";
        self.add_filler_to_chats_for_perf(count, &section.repeat(60), cx);
    }

    /// The Markdown of long replies that the shown chat holds.
    pub fn held_markdown_for_perf(&self, cx: &App) -> Vec<WeakEntity<TextViewState>> {
        let Some(session) = (self.active_agent_session_id(cx))
            .and_then(|chat_key| self.agent_session_ref(chat_key, cx))
        else {
            return Vec::new();
        };
        (session.state.messages.iter())
            .flat_map(|message| session.ui.timeline.markdown_states(message.id))
            .map(|(_, state)| state.downgrade())
            .collect()
    }

    fn add_filler_to_chats_for_perf(&self, count: usize, filler: &str, cx: &mut Context<'_, Self>) {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return;
        };
        test_support::add_replies(&cwd, count, filler, cx);
    }

    /// Sets the transient next-message suggestion on `chat_id` (`perf_harness`).
    pub fn set_prompt_suggestion_for_perf(
        &self,
        chat_id: Option<&str>,
        suggestion: Option<&str>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return;
        };
        test_support::set_prompt_suggestion(&cwd, chat_id, suggestion, cx);
    }
}
