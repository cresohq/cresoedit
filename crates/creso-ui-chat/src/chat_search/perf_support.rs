//! Hooks for the chat search render-count scenario (`perf_harness`).

use creso_kit::{App, BorrowAppContext as _, Context, Window};
use creso_ui_agents::agent_registry::runtime::StoreLoadState;
use creso_ui_agents::editor::AgentHost;
use creso_ui_agents::editor::AppChats as _;

use super::ChatSearchTarget;
use crate::archive_preview::open_chat_search_hit;
use crate::{AgentPanelView, AgentSessionState, Chat, ChatContext};
use creso_ui_agents::agent_registry::AgentRegistry;

impl AgentPanelView {
    /// Takes this project's chats out and marks its store as still loading, as right after
    /// switching to a project whose chats are not read yet. Returns the chats taken out.
    pub fn start_loading_chats_for_perf(
        &self,
        cx: &mut Context<'_, Self>,
    ) -> Vec<AgentSessionState> {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return Vec::new();
        };
        cx.update_chat_state::<AgentRegistry, _>(|registry, _| {
            let runtime = registry.ensure_workspace_mut(&cwd, false);
            runtime.load_state = StoreLoadState::Loading;
            std::mem::take(&mut runtime.sessions)
        })
    }

    /// Ends the load started by `start_loading_chats_for_perf`: puts the chats back and tells
    /// the windows, as the registry does once a store has loaded. `false` without a host.
    pub fn finish_loading_chats_for_perf(
        &self,
        sessions: Vec<AgentSessionState>,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let (Some(cwd), Some(host)) = (self.state.attached_cwd.clone(), AgentHost::get(cx)) else {
            return false;
        };
        let (attached, visible) = cx.update_chat_state::<AgentRegistry, _>(|registry, _| {
            let runtime = registry.ensure_workspace_mut(&cwd, false);
            runtime.sessions = sessions;
            runtime.load_state = StoreLoadState::Loaded;
            let visible = runtime
                .visible_sessions(&self.state.profiles)
                .map(|session| session.chat_id.clone())
                .collect();
            (runtime.attached_windows.clone(), visible)
        });
        (host.reconcile_window_selections)(&cwd, &attached, visible, cx);
        true
    }

    /// Moves the archived chat `chat_id` back into the chat list without starting its agent,
    /// as a finished restore does, and tells the windows the archive changed. `false` when the
    /// chat is not archived.
    pub fn restore_archived_chat_for_perf(
        &self,
        chat_id: &str,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return false;
        };
        let restored = cx.update_chat_state::<AgentRegistry, _>(|registry, _| {
            let runtime = registry.ensure_workspace_mut(&cwd, false);
            let entry = runtime.chat_store.archived_chat(chat_id).cloned()?;
            let stored = entry.load_for_workspace(&cwd).ok()?;
            let local_id = 950_000 + u64::try_from(runtime.sessions.len()).unwrap_or_default();
            let session = AgentSessionState::from_stored(local_id, stored, false);
            if !runtime
                .chat_store
                .restore(&entry, session.to_stored_chat(false))
            {
                return None;
            }
            runtime.sessions.push(session);
            registry.session_index.insert(local_id, cwd.clone());
            Some(())
        });
        if restored.is_none() {
            return false;
        }
        AgentRegistry::notify_archive_changed(&cwd, &mut cx.chats());
        true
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
            .and_then(|id| self.runtime(cx)?.session(id))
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
