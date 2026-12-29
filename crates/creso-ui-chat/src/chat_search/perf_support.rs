//! Hooks for the chat search render-count scenario (`perf_harness`).

use creso_kit::{App, Context, Window};
use creso_ui_agents::test_support::{self, TakenChats};

use super::ChatSearchTarget;
use crate::archive_preview::open_chat_search_hit;
use crate::{AgentPanelView, Chat, ChatContext};

impl AgentPanelView {
    /// Takes this project's chats out and marks its store as still loading, as right after
    /// switching to a project whose chats are not read yet. Returns the chats taken out.
    pub fn start_loading_chats_for_perf(&self, cx: &mut Context<'_, Self>) -> TakenChats {
        let cwd = self.state.attached_cwd.clone();
        cwd.map_or_default(|cwd| test_support::start_loading(&cwd, cx))
    }

    /// Ends the load started by `start_loading_chats_for_perf`: puts the chats back. `false`
    /// without a project.
    pub fn finish_loading_chats_for_perf(
        &self,
        chats: TakenChats,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return false;
        };
        test_support::finish_loading(&cwd, chats, cx);
        true
    }

    /// Moves the archived chat `chat_id` back into the chat list without starting its agent,
    /// as a finished restore does. `false` when the chat is not archived.
    pub fn restore_archived_chat_for_perf(
        &self,
        chat_id: &str,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let cwd = self.state.attached_cwd.clone();
        cwd.is_some_and(|cwd| test_support::restore_archived(&cwd, chat_id, cx))
    }

    /// The text in the chat search field.
    pub fn chat_search_text_for_perf(&self, cx: &App) -> String {
        let input = self.chat_search_field.read(cx).input.read(cx);
        input.value().to_string()
    }

    /// Focuses the chat search field.
    pub fn focus_chat_search_for_perf(&self, window: &mut Window, cx: &mut App) {
        let input = self.chat_search_field.read(cx).input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Whether the results replace the chat list, and each hit's chat title, whether it is
    /// archived, and its matching message.
    pub fn chat_search_for_perf(&self, cx: &App) -> (bool, Vec<(String, bool, Option<usize>)>) {
        let hits = self
            .chat_search
            .read(cx)
            .hits
            .iter()
            .map(|row| {
                (
                    row.hit.title.clone(),
                    row.hit.archived,
                    row.hit.found.message_index,
                )
            })
            .collect();
        (self.chat_search_active, hits)
    }

    /// The selected chat and whether its timeline follows new messages.
    pub fn active_timeline_for_perf(&self, cx: &App) -> Option<(String, bool)> {
        let chat_id = self.state.active_chat_id.clone()?;
        let following = self
            .state
            .ui_by_chat
            .get(&chat_id)?
            .timeline
            .is_following_tail();
        let title = self
            .active_agent_session_id(cx)
            .and_then(|id| self.runtime(cx)?.chat(id))
            .map(|session| session.title.clone())?;
        Some((title, following))
    }
}

impl Chat {
    /// Opens the first message of the active chat `chat_id` as a search result.
    pub fn open_chat_search_hit_for_perf(
        &mut self,
        chat_id: String,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let target = ChatSearchTarget {
            chat_id,
            archived: false,
            message_index: Some(0),
        };
        open_chat_search_hit(self, &target, window, cx);
    }
}
