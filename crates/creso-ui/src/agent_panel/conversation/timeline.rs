//! The chat timeline: a virtual list of messages in its own cached view.
//!
//! As part of the panel, every panel render (a composer keystroke, a caret blink, a scroll
//! notification) rebuilt the visible Markdown rows. As its own view, sized by the conversation
//! column rather than its rows, the timeline is reused while the rest of the panel changes. A
//! scroll notifies only this view, so the panel is spliced from the last frame and the list's
//! scroll layer can composite the rows it already painted.
//!
//! Rows read the panel instead of updating it: an update while the window draws counts as a
//! write, and a row that wrote what other rows read would make them all render again.

use crate::agent_panel::AgentPanelView;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, FollowMode, InteractiveElement, IntoElement,
    ListAlignment, ListOffset, ListState, ParentElement, Render, StyleRefinement, Styled,
    WeakEntity, Window, div, list, px,
};

use crate::agent_panel::AgentSessionRef;

pub(in crate::agent_panel) struct Timeline(ListState);

/// Renders the active chat's timeline apart from the rest of the agent panel.
pub(in crate::agent_panel) struct TimelineView {
    panel: WeakEntity<AgentPanelView>,
}

impl TimelineView {
    pub(in crate::agent_panel) const fn new(panel: WeakEntity<AgentPanelView>) -> Self {
        Self { panel }
    }

    /// The slot the conversation column gives the timeline: the space its other rows leave.
    pub(in crate::agent_panel) fn slot_style() -> StyleRefinement {
        StyleRefinement::default()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
    }
}

impl Render for TimelineView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("TimelineView");
        let Some(panel) = self.panel.upgrade() else {
            return div().into_any_element();
        };
        let cx: &App = cx;
        let this = panel.read(cx);
        this.timeline_session_id(cx)
            .and_then(|id| this.agent_session_ref(id, cx))
            .map_or_else(
                || div().into_any_element(),
                |session| {
                    let has_connecting_prompt = session.connecting_prompt().is_some();
                    AgentPanelView::render_session_timeline(
                        session,
                        has_connecting_prompt,
                        self.panel.clone(),
                        cx,
                    )
                },
            )
    }
}

impl Timeline {
    pub(in crate::agent_panel) fn new() -> Self {
        let timeline = Self(ListState::new(0, ListAlignment::Top, px(160.0)));
        timeline.pin_to_bottom();
        timeline
    }

    pub(in crate::agent_panel) fn pin_to_bottom(&self) {
        self.0.set_follow_mode(FollowMode::Tail);
    }

    pub(in crate::agent_panel) fn sync_message_count(&self, count: usize) {
        let old_count = self.0.item_count();
        if old_count != count {
            self.0.splice(
                old_count.min(count)..old_count,
                count.saturating_sub(old_count),
            );
        }
    }

    /// Scrolls to the message at `index` of a chat with `count` messages and stops following
    /// new content until the user scrolls back to the bottom.
    pub(in crate::agent_panel) fn reveal_message(&self, index: usize, count: usize) {
        self.sync_message_count(count);
        self.0.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(0.0),
        });
    }

    #[cfg(test)]
    pub(in crate::agent_panel) fn is_following_tail(&self) -> bool {
        self.0.is_following_tail()
    }

    pub(in crate::agent_panel) fn set_edit_focus(&self, index: usize, focus: Option<FocusHandle>) {
        self.0.splice_focusable(index..index + 1, [focus]);
    }
}

impl AgentPanelView {
    fn render_session_timeline(
        session: AgentSessionRef<'_>,
        has_connecting_prompt: bool,
        panel: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let local_id = session.state.local_id;
        let message_count = session.state.messages.len() + usize::from(has_connecting_prompt);
        session.ui.timeline.sync_message_count(message_count);
        // A cached view's root fills its slot itself; the cache does not stretch it.
        let timeline = div()
            .id(("agent-timeline-scroll", local_id))
            .flex()
            .flex_col()
            .size_full();

        if message_count == 0 {
            let model_hint = session
                .state
                .active_model_label()
                .map_or_else(String::new, |m| format!(" · {m}"));
            return timeline
                .child(
                    div().py_3().text_xs().text_color(cx.theme().muted_foreground).child(format!(
                        "{} ready{model_hint}. Drop files or tabs here, or press {} to attach code.",
                        session.state.provider.display_name(),
                        crate::actions::shortcut_text("{attach_selection_to_agent}")
                    )),
                )
                .into_any_element();
        }

        timeline
            .child(
                list(session.ui.timeline.0.clone(), move |index, _, cx| {
                    render_span!("timeline_row");
                    panel
                        .upgrade()
                        .and_then(|panel| Self::render_timeline_row(&panel, local_id, index, cx))
                        .unwrap_or_else(|| div().into_any_element())
                })
                .flex_1()
                .min_h(px(0.0))
                .py_1()
                .pr_1(),
            )
            .into_any_element()
    }

    fn render_timeline_row(
        panel: &gpui_kit::Entity<Self>,
        local_id: creso_agents::LocalSessionId,
        index: usize,
        cx: &App,
    ) -> Option<AnyElement> {
        let this = panel.read(cx);
        let session = this.agent_session_ref(local_id, cx)?;
        let (id, row) = if let Some(msg) = session.state.messages.get(index) {
            (
                ("timeline-message", msg.id),
                this.render_chat_message(session, msg, cx),
            )
        } else {
            let prompt = session.connecting_prompt()?;
            (
                ("timeline-connecting-prompt", prompt.id),
                this.render_connecting_prompt(session, prompt, cx),
            )
        };
        Some(div().id(id).pb_3().child(row).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appending_rows_preserves_scrollback_and_rewind_removes_the_tail() {
        let timeline = Timeline::new();
        timeline.sync_message_count(100);
        let anchor = ListOffset {
            item_ix: 25,
            offset_in_item: px(10.0),
        };
        timeline.0.scroll_to(anchor);
        timeline.sync_message_count(103);
        assert_eq!(timeline.0.item_count(), 103);
        assert_eq!(timeline.0.logical_scroll_top(), anchor);
        assert!(!timeline.0.is_following_tail());

        timeline.sync_message_count(40);
        assert_eq!(timeline.0.item_count(), 40);
        assert_eq!(timeline.0.logical_scroll_top(), anchor);
        timeline.pin_to_bottom();
        assert!(timeline.0.is_following_tail());
        assert_eq!(timeline.0.logical_scroll_top().item_ix, 40);
    }
}
