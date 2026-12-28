//! Hooks for the render-count scenarios of the agent chat lists (`perf_harness`).

use creso_kit::{App, Bounds, Context, Pixels};

use crate::agent_panel::AgentPanelView;

impl AgentPanelView {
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
