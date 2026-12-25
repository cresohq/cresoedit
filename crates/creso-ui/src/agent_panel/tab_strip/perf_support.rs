//! Hooks for the render-count scenarios of the agent chat lists (`perf_harness`).

use creso_agents::AgentRunState;
use gpui_kit::{App, BorrowAppContext as _, Bounds, Context, Pixels};

use crate::agent_panel::{AgentPanelView, AgentSessionState};
use crate::agent_registry::AgentRegistry;

impl AgentPanelView {
    /// Adds `count` idle, disconnected chats to this window's project, with the first selected.
    ///
    /// Returns `false` when the panel is not attached to a project or no provider is enabled.
    pub(crate) fn add_idle_chats_for_perf(
        &mut self,
        count: usize,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return false;
        };
        let Some(provider) = self.state.profiles.enabled_providers().next() else {
            return false;
        };
        let first_chat = cx.update_global::<AgentRegistry, _>(|registry, _| {
            let mut first_chat = None;
            for index in 0..count {
                let runtime = registry.ensure_workspace_mut(&cwd, false);
                let chat_id = runtime.alloc_chat_id(provider);
                first_chat.get_or_insert_with(|| chat_id.clone());
                let local_id = 900_000 + u64::try_from(index).unwrap_or_default();
                let mut session = AgentSessionState::new(
                    local_id,
                    chat_id,
                    cwd.clone(),
                    provider,
                    None,
                    None,
                    format!("Chat number {index}"),
                );
                session.run_state = AgentRunState::Idle;
                session.hub_connected = false;
                runtime.sessions.push(session);
                registry.session_index.insert(local_id, cwd.clone());
            }
            first_chat
        });
        self.reconcile_visible_chats(cx);
        self.state.active_chat_id = first_chat;
        cx.notify();
        true
    }

    /// The visible part of the dock's chat tab row and its scroll offset.
    pub(crate) fn chat_tab_row_for_perf(&self, cx: &App) -> (Bounds<Pixels>, Pixels) {
        let strip = self.tab_strip.read(cx);
        (strip.scroll.bounds(), strip.scroll.offset().x)
    }

    /// Selects the visible chat at `index`; returns `false` when there is none.
    pub(crate) fn select_chat_for_perf(
        &mut self,
        index: usize,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(chat_id) = self
            .visible_agent_sessions(cx)
            .get(index)
            .map(|session| session.chat_id.clone())
        else {
            return false;
        };
        self.state.active_chat_id = Some(chat_id);
        cx.notify();
        true
    }

    /// Whether each visible chat is marked, in tab order.
    pub(crate) fn chat_marks_for_perf(&self, cx: &App) -> Vec<bool> {
        let sessions = self.visible_agent_sessions(cx);
        sessions.iter().map(|session| session.marked).collect()
    }

    /// The laid-out chat tabs (Expanded rows or the Compact row) and whether they overflow one
    /// row.
    pub(crate) fn chat_tabs_for_perf(&self, cx: &App) -> (Vec<Bounds<Pixels>>, bool) {
        let strip = self.tab_strip.read(cx);
        let tabs = if self.state.config.chat_tabs.is_compact() {
            (0..strip.scroll.children_count())
                .filter_map(|index| strip.scroll.bounds_for_item(index))
                .collect()
        } else {
            strip.wrapped_tabs.borrow().clone()
        };
        (tabs, strip.overflows.get())
    }

    /// How far the fullscreen sidebar's active chat list is scrolled down.
    pub(crate) fn sidebar_chats_offset_for_perf(&self) -> Pixels {
        self.rail_scroll.offset_for_perf()
    }
}
