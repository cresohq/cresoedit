//! Hooks for the chat search render-count scenario (`perf_harness`).

use std::sync::Arc;

use creso_agents::{ChatMessage, ChatMessageRole};
use creso_ui_agents::agent_registry::runtime::StoreLoadState;
use creso_ui_agents::host::AgentHost;
use gpui_kit::{App, BorrowAppContext as _, Context, Window};

use crate::agent_panel::{AgentPanelView, AgentSessionState};
use crate::agent_registry::AgentRegistry;

impl AgentPanelView {
    /// Appends `count` replies to every chat of this window's project: the first names the
    /// chat, the others are long filler.
    pub(crate) fn add_replies_to_chats_for_perf(&self, count: usize, cx: &mut Context<'_, Self>) {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return;
        };
        cx.update_global::<AgentRegistry, _>(|registry, _| {
            let runtime = registry.ensure_workspace_mut(&cwd, false);
            for session in &mut runtime.sessions {
                for index in 0..count {
                    let id = u64::try_from(session.messages.len()).unwrap_or_default();
                    let text = if index == 0 {
                        format!("A reply in {}", session.title)
                    } else {
                        "Filler line of a long reply.\n".repeat(20)
                    };
                    session.messages.push(Arc::new(ChatMessage {
                        id,
                        role: ChatMessageRole::Assistant,
                        text,
                        thinking: String::new(),
                        tool_calls: Vec::new(),
                        context_chips: Vec::new(),
                        checkpoint: None,
                        plan: None,
                        is_streaming: false,
                    }));
                }
            }
        });
    }

    /// Takes this project's chats out and marks its store as still loading, as right after
    /// switching to a project whose chats are not read yet. Returns the chats taken out.
    pub(crate) fn start_loading_chats_for_perf(
        &self,
        cx: &mut Context<'_, Self>,
    ) -> Vec<AgentSessionState> {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return Vec::new();
        };
        cx.update_global::<AgentRegistry, _>(|registry, _| {
            let runtime = registry.ensure_workspace_mut(&cwd, false);
            runtime.load_state = StoreLoadState::Loading;
            std::mem::take(&mut runtime.sessions)
        })
    }

    /// Ends the load started by `start_loading_chats_for_perf`: puts the chats back and tells
    /// the windows, as the registry does once a store has loaded. `false` without a host.
    pub(crate) fn finish_loading_chats_for_perf(
        &self,
        sessions: Vec<AgentSessionState>,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let (Some(cwd), Some(host)) = (self.state.attached_cwd.clone(), AgentHost::get(cx)) else {
            return false;
        };
        let (attached, visible) = cx.update_global::<AgentRegistry, _>(|registry, _| {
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

    /// The text in the chat search field.
    pub(crate) fn chat_search_text_for_perf(&self, cx: &App) -> String {
        let input = self.chat_search_field.read(cx).input.read(cx);
        input.value().to_string()
    }

    /// Focuses the chat search field.
    pub(crate) fn focus_chat_search_for_perf(&self, window: &mut Window, cx: &mut App) {
        let input = self.chat_search_field.read(cx).input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Whether the results replace the chat list, and each hit's chat title, whether it is
    /// archived, and its matching message.
    pub(crate) fn chat_search_for_perf(
        &self,
        cx: &App,
    ) -> (bool, Vec<(String, bool, Option<usize>)>) {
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
    pub(crate) fn active_timeline_for_perf(&self, cx: &App) -> Option<(String, bool)> {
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
