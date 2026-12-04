use crate::agent_panel::AgentPanelView;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, FocusHandle, FollowMode, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, Styled, div, list, px,
};

use crate::agent_panel::AgentSessionRef;

pub(in crate::agent_panel) struct Timeline(ListState);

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

    pub(in crate::agent_panel) fn set_edit_focus(&self, index: usize, focus: Option<FocusHandle>) {
        self.0.splice_focusable(index..index + 1, [focus]);
    }
}

impl AgentPanelView {
    pub(super) fn render_session_timeline(
        session: AgentSessionRef<'_>,
        has_connecting_prompt: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let local_id = session.state.local_id;
        let message_count = session.state.messages.len() + usize::from(has_connecting_prompt);
        session.ui.timeline.sync_message_count(message_count);
        let timeline = div()
            .id(("agent-timeline-scroll", local_id))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0));

        if message_count == 0 {
            let model_hint = session
                .state
                .active_model_label()
                .map_or_else(String::new, |m| format!(" · {m}"));
            return timeline.child(
                div().py_3().text_xs().text_color(cx.theme().muted_foreground).child(format!(
                    "{} ready{model_hint}. Drop files or tabs here, or press ⌘⇧L to attach code.",
                    session.state.provider.display_name()
                )),
            );
        }

        let panel = cx.weak_entity();
        timeline.child(
            list(session.ui.timeline.0.clone(), move |index, _, cx| {
                render_span!("timeline_row");
                panel
                    .update(cx, |this, cx| {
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
                    })
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| div().into_any_element())
            })
            .flex_1()
            .min_h(px(0.0))
            .py_1()
            .pr_1(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::ListOffset;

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
