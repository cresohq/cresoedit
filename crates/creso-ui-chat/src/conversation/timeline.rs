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

mod markdown_rows;
mod scroll_guard;

use creso_chats_client::copy::ChatKey;
use std::cell::RefCell;
use std::rc::Rc;

use crate::AgentPanelView;
use crate::config::ReadAloudButton;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, FollowMode, InteractiveElement,
    IntoElement, ListAlignment, ListOffset, ListState, ParentElement, Rems, Render,
    StyleRefinement, Styled, WeakEntity, Window, div, list, prelude::FluentBuilder as _, px,
};

use self::markdown_rows::{RowMessage, RowUpdate, TimelineMarkdown};
use self::scroll_guard::ScrollGuard;
use crate::AgentSessionRef;
use crate::chat_column::in_column;
pub(crate) use markdown_rows::{HeldStates, MarkdownPart};

/// How many rows above and below a drawn row get their Markdown prepared, so a long body's
/// background parse has landed before the row scrolls into view.
const PREPARED_ROWS: usize = 3;

/// How many viewports above and below the visible rows a row keeps its Markdown. More than the two
/// a scroll layer paints ahead, so no row is dropped that is still drawn.
const KEPT_VIEWPORTS: f32 = 3.0;

/// The chat's virtual list, and what keeps the heights it scrolls by final: the held Markdown
/// states of long bodies (`markdown_rows`) and the wheel guard for rows still parsing
/// (`scroll_guard`).
pub(crate) struct Timeline(ListState, RowMeasurement);

/// Shared by the timeline, its list's readiness check, and the rows it renders.
#[derive(Clone, Default)]
struct RowMeasurement {
    markdown: Rc<RefCell<TimelineMarkdown>>,
    guard: ScrollGuard,
}

impl RowMeasurement {
    /// Brings the held Markdown states of the row `index`, which is about to be drawn, and of the
    /// rows around it up to date with their messages. Rows whose message did not change are
    /// skipped after a cheap comparison.
    fn prepare_row<'a>(
        &self,
        index: usize,
        message_at: impl Fn(usize) -> Option<RowMessage<'a>>,
    ) -> Vec<RowUpdate> {
        // A message being edited is drawn wherever the list is scrolled, to keep its focus.
        let around = if message_at(index).is_some_and(|row| row.editing) {
            0
        } else {
            PREPARED_ROWS
        };
        let markdown = self.markdown.borrow();
        let rows = (index.saturating_sub(around)..=index + around)
            .filter(|row| *row == index || !markdown.is_waiting(*row));
        markdown.updates(rows, message_at)
    }

    /// Applies what [`Self::prepare_row`] found for the row `index` and readies it for drawing.
    ///
    /// The rows around it follow once the frame is drawn. A state made while the timeline draws
    /// counts as read by it, and the end of its background parse would draw the timeline again
    /// for a row that is not in view.
    fn apply(&self, index: usize, updates: Vec<RowUpdate>, cx: &mut App) {
        let mut markdown = self.markdown.borrow_mut();
        if markdown.apply_drawn(index, updates, cx) {
            let markdown = self.markdown.clone();
            cx.defer(move |cx| markdown.borrow_mut().apply_waiting(cx));
        }
        markdown.settle(index, cx);
    }

    /// An invisible element to draw over the timeline after its list: it holds back wheel steps
    /// over rows still parsing and drops the Markdown of rows far from the visible ones.
    fn after_list(&self, list: ListState) -> impl IntoElement + use<> {
        let markdown = self.markdown.clone();
        self.guard.element(list, move |list, window, cx| {
            let near =
                list.items_near_viewport(list.viewport_bounds().size.height * KEPT_VIEWPORTS);
            let near = near.start.saturating_sub(PREPARED_ROWS)..near.end + PREPARED_ROWS;
            markdown.borrow_mut().keep_near(near, window, cx);
        })
    }
}

/// Renders the active chat's timeline apart from the rest of the agent panel.
pub(crate) struct TimelineView {
    panel: WeakEntity<AgentPanelView>,
}

impl TimelineView {
    pub(crate) const fn new(panel: WeakEntity<AgentPanelView>) -> Self {
        Self { panel }
    }

    /// The slot the conversation column gives the timeline: the space its other rows leave.
    pub(crate) fn slot_style() -> StyleRefinement {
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
                    this.render_session_timeline(
                        session,
                        has_connecting_prompt,
                        this.chat_column(),
                        self.panel.clone(),
                        cx,
                    )
                },
            )
    }
}

impl Timeline {
    pub(crate) fn new() -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(160.0));
        let rows = RowMeasurement::default();
        list.set_item_measurement_readiness({
            let rows = rows.clone();
            move |index, cx| {
                let ready = rows.markdown.borrow().row_ready(index, cx);
                if !ready {
                    rows.guard.note_unready();
                }
                ready
            }
        });
        let timeline = Self(list, rows);
        timeline.pin_to_bottom();
        timeline
    }

    /// The held Markdown states of the message `msg_id`, for drawing its row.
    pub(crate) fn markdown_states(&self, msg_id: u64) -> HeldStates {
        self.1.markdown.borrow().states(msg_id)
    }

    pub(crate) fn pin_to_bottom(&self) {
        self.0.set_follow_mode(FollowMode::Tail);
    }

    /// Keeps the rows where they are while one of them grows or shrinks (a disclosure opening).
    /// Following the newest message would otherwise keep the bottom in view and push the
    /// opened content up out of sight. Following resumes once the user scrolls to the bottom.
    pub(crate) fn hold_position(&self) {
        self.0.pause_following_tail();
    }

    pub(crate) fn sync_message_count(&self, count: usize) {
        let old_count = self.0.item_count();
        if count < old_count {
            self.1.markdown.borrow_mut().truncate(count);
        }
        if old_count != count {
            self.0.splice(
                old_count.min(count)..old_count,
                count.saturating_sub(old_count),
            );
        }
    }

    /// Scrolls to the message at `index` of a chat with `count` messages and stops following
    /// new content until the user scrolls back to the bottom.
    pub(crate) fn reveal_message(&self, index: usize, count: usize) {
        self.sync_message_count(count);
        self.0.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(0.0),
        });
    }

    /// Measures every row again (after the chat column got another width; the list itself only
    /// notices a change of its own width).
    pub(crate) fn remeasure(&self) {
        self.0.remeasure();
    }

    pub(crate) fn is_following_tail(&self) -> bool {
        self.0.is_following_tail()
    }

    pub(crate) fn visible_range(&self) -> std::ops::Range<usize> {
        self.0.items_near_viewport(px(0.0))
    }

    pub(crate) fn set_edit_focus(&self, index: usize, focus: Option<FocusHandle>) {
        self.0.splice_focusable(index..index + 1, [focus]);
    }
}

impl AgentPanelView {
    fn render_session_timeline(
        &self,
        session: AgentSessionRef<'_>,
        has_connecting_prompt: bool,
        column: Option<Rems>,
        panel: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let chat_key = session.state.chat_key;
        // A cached view's root fills its slot itself; the cache does not stretch it.
        let timeline = div()
            .id(("agent-timeline-scroll", chat_key.number()))
            .flex()
            .flex_col()
            .size_full();

        // The transcript is on its way. The list keeps its rows, and with them its position.
        if !session.state.is_read() && session.state.message_count() > 0 {
            return timeline.into_any_element();
        }
        let message_count = session.state.messages.len() + usize::from(has_connecting_prompt);
        session.ui.timeline.sync_message_count(message_count);

        if message_count == 0 {
            let model_hint = session
                .state
                .active_model_label()
                .map_or_else(String::new, |m| format!(" · {m}"));
            // Clipped: when banners below squeeze the slot, the hint must not draw over them.
            return timeline
                .overflow_hidden()
                .child(in_column(
                    column,
                    div()
                        .py_3()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr!(
                            "agents.timeline.ready_drop_files_or_tabs_here",
                            provider = session.state.provider.display_name(),
                            model_hint,
                            shortcut_text = creso_ui_shared::actions::shortcut_text(
                                "{attach_selection_to_agent}"
                            )
                        )),
                ))
                .into_any_element();
        }

        let list_state = session.ui.timeline.0.clone();
        let rows = session.ui.timeline.1.clone();
        let after_list = rows.after_list(list_state.clone());
        let floating_read = self.render_floating_read_button(session, column, cx);
        let has_floating_read = floating_read.is_some();
        timeline
            .relative()
            .child(
                list(list_state, move |index, _, cx| {
                    render_span!("timeline_row");
                    let Some(panel) = panel.upgrade() else {
                        return div().into_any_element();
                    };
                    Self::prepare_markdown_rows(&panel, chat_key, index, &rows, cx);
                    Self::render_timeline_row(&panel, chat_key, index, cx)
                        .unwrap_or_else(|| div().into_any_element())
                })
                .flex_1()
                .min_h(px(0.0))
                .pt_1()
                .pb(if has_floating_read {
                    px(44.0)
                } else {
                    px(4.0)
                })
                // A centered column lines up with the header and the composer without it.
                .when(column.is_none(), Styled::pr_1),
            )
            // After the list, so it sees the list's layout of this frame.
            .child(after_list)
            .children(floating_read)
            .into_any_element()
    }

    fn render_floating_read_button(
        &self,
        session: AgentSessionRef<'_>,
        column: Option<Rems>,
        cx: &App,
    ) -> Option<Div> {
        if self.state.config.read_aloud != ReadAloudButton::Play
            || session.ui.reading.is_some()
            || !crate::read_aloud::has_finished_reply(&session.state.messages)
        {
            return None;
        }
        let chat_key = session.state.chat_key;
        let theme = cx.theme();
        let pill = div()
            .rounded_full()
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .child(
                Button::new(("floating-read-aloud-btn", chat_key.number()))
                    .debug_selector(|| String::from("floating-read-aloud-btn"))
                    .ghost()
                    .rounded_full()
                    .icon(Icon::new(LucideIcon::Volume2).small())
                    .label(tr!("agents.read_aloud.read_aloud"))
                    .tooltip(tr!("agents.read_aloud.read_aloud"))
                    .accessibility_label(tr!("agents.read_aloud.read_aloud"))
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        crate::read_aloud::read_floating(this, chat_key, window, cx);
                    })),
            );
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_2()
                .child(in_column(
                    column,
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .when(column.is_none(), Styled::pr_2)
                        .child(pill),
                )),
        )
    }

    /// Brings the held Markdown of the row `index` and those around it up to date before it is
    /// drawn (see [`RowMeasurement::prepare_row`]).
    fn prepare_markdown_rows(
        panel: &Entity<Self>,
        chat_key: ChatKey,
        index: usize,
        rows: &RowMeasurement,
        cx: &mut App,
    ) {
        let updates = {
            let this = panel.read(cx);
            let Some(session) = this.agent_session_ref(chat_key, cx) else {
                return;
            };
            rows.prepare_row(index, |row| {
                let msg = session.state.messages.get(row)?;
                Some(RowMessage {
                    msg,
                    thinking_expanded: session.ui.expanded_thoughts.contains(&msg.id),
                    editing: (session.ui.rewind_edit.as_ref())
                        .is_some_and(|edit| edit.id == msg.id),
                })
            })
        };
        rows.apply(index, updates, cx);
    }

    fn render_timeline_row(
        panel: &creso_kit::Entity<Self>,
        chat_key: ChatKey,
        index: usize,
        cx: &App,
    ) -> Option<AnyElement> {
        let this = panel.read(cx);
        let session = this.agent_session_ref(chat_key, cx)?;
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
        Some(
            div()
                .id(id)
                .w_full()
                .pb_3()
                .child(in_column(this.chat_column(), row))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod disclosure_tests;
#[cfg(test)]
mod kept_rows_tests;
#[cfg(test)]
mod scroll_tests;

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
