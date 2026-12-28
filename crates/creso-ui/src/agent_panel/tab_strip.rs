//! The AI Agent Dock's chat tab strip in its own view. The AI workspace shows the same strip above
//! the chat while its chat sidebar is collapsed, always as one row.
//!
//! **Expanded** wraps the tabs onto as many lines as they need (the original layout).
//! **Compact** keeps them on one row that scrolls sideways. In Compact view the panel draws this
//! view cached in a fixed-height slot, so a scroll notifies only the strip and the panel around
//! it is spliced from the last frame. Expanded grows with its rows, so it cannot be cached; it
//! does not scroll either.
//!
//! Whether the tabs fit into one row, and the scroll that brings the active chat into view, need
//! this frame's layout. A canvas after the tabs measures them once they are laid out and asks for
//! one more strip render when the result changes what the strip shows (see [`geometry`]).
//!
//! While the Compact row overflows, arrow buttons at its edges page it sideways. They are enabled
//! from the same edge state as the fades, and a click notifies only the strip.

mod geometry;
#[cfg(all(test, not(target_os = "linux")))]
mod perf_support;
pub(super) mod tab_box;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::{
    AnyElement, App, Bounds, Context, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels,
    Render, ScrollHandle, StatefulInteractiveElement, StyleRefinement, Styled, WeakEntity, Window,
    canvas, div, linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px, rems,
};

use super::AgentPanelView;
use geometry::{EdgeFades, ScrollStep, reveal_offset, row_overflows, step_offset};

/// Height of the Compact row, and the least height of the Expanded strip, so a single row looks
/// the same in both views.
const ROW_HEIGHT_REMS: f32 = 2.0;
/// Space between tabs (`gap_1`).
const TAB_GAP_REMS: f32 = 0.25;
/// Width of the fades over the edges that hide tabs.
const FADE_WIDTH: f32 = 20.0;

/// The dock's chat tabs; see the module docs.
pub(in crate::agent_panel) struct ChatTabStripView {
    panel: WeakEntity<AgentPanelView>,
    scroll: ScrollHandle,
    /// Tab bounds of the Expanded layout, recorded when its row is laid out.
    wrapped_tabs: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// Whether the tabs need more than one row, measured after the last layout.
    overflows: Rc<Cell<bool>>,
    /// The chat last brought into view in Compact view, so a scroll by the user is kept until
    /// another chat is selected.
    revealed_chat: Option<String>,
}

/// What a render showed, for the measuring canvas to compare with this frame's layout.
#[derive(Clone, Copy)]
struct Shown {
    compact: bool,
    overflows: bool,
    fades: EdgeFades,
    reveal: Option<usize>,
}

impl ChatTabStripView {
    pub(in crate::agent_panel) fn new(panel: WeakEntity<AgentPanelView>) -> Self {
        Self {
            panel,
            scroll: ScrollHandle::new(),
            wrapped_tabs: Rc::default(),
            overflows: Rc::default(),
            revealed_chat: None,
        }
    }

    /// The fixed slot the panel gives the cached Compact row.
    pub(in crate::agent_panel) fn compact_slot_style() -> StyleRefinement {
        StyleRefinement::default()
            .w_full()
            .h(rems(ROW_HEIGHT_REMS))
            .flex_shrink_0()
    }

    /// Measures the laid-out tabs: records whether they overflow one row, scrolls a newly
    /// selected chat into view, and renders the strip again if what it shows is out of date.
    fn measure(
        &self,
        shown: Shown,
    ) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let scroll = self.scroll.clone();
        let wrapped_tabs = self.wrapped_tabs.clone();
        let overflows = self.overflows.clone();
        move |strip: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let tabs: Vec<Bounds<Pixels>> = if shown.compact {
                (0..scroll.children_count())
                    .filter_map(|index| scroll.bounds_for_item(index))
                    .collect()
            } else {
                wrapped_tabs.borrow().clone()
            };
            let widths: Vec<f32> = tabs.iter().map(|tab| f32::from(tab.size.width)).collect();
            let gap = f32::from(window.rem_size()) * TAB_GAP_REMS;
            let now_overflows = row_overflows(&widths, gap, f32::from(strip.size.width));
            overflows.set(now_overflows);
            let mut stale = now_overflows != shown.overflows;

            if shown.compact {
                let viewport = scroll.bounds();
                let offset = scroll.offset();
                if let Some(tab) = shown.reveal.and_then(|index| tabs.get(index)) {
                    let target = reveal_offset(
                        f32::from(tab.left() - viewport.left()),
                        f32::from(tab.size.width),
                        f32::from(viewport.size.width),
                        f32::from(offset.x),
                    );
                    if (target - f32::from(offset.x)).abs() > f32::EPSILON {
                        scroll.set_offset(point(px(target), offset.y));
                        stale = true;
                    }
                }
                let fades = if now_overflows {
                    EdgeFades::new(
                        f32::from(scroll.offset().x),
                        f32::from(scroll.max_offset().x),
                    )
                } else {
                    EdgeFades::default()
                };
                stale |= fades != shown.fades;
            }

            if stale {
                window.request_animation_frame();
            }
        }
    }

    /// The tabs on one scrolling row (Compact) or wrapped onto as many rows as they need.
    fn render_row(
        &self,
        compact: bool,
        tabs: impl IntoIterator<Item = impl IntoElement>,
    ) -> AnyElement {
        if compact {
            div()
                .id("dock-session-tabs-row")
                .flex()
                .flex_row()
                .items_center()
                .gap(rems(TAB_GAP_REMS))
                .size_full()
                .overflow_x_scroll()
                .track_scroll(&self.scroll)
                .children(tabs)
                .into_any_element()
        } else {
            let wrapped_tabs = self.wrapped_tabs.clone();
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(rems(TAB_GAP_REMS))
                .w_full()
                .min_h(rems(ROW_HEIGHT_REMS))
                .on_children_prepainted(move |bounds, _, _| *wrapped_tabs.borrow_mut() = bounds)
                .children(tabs)
                .into_any_element()
        }
    }

    /// Pages the Compact row one step towards its start or end.
    fn scroll_tabs(&self, step: ScrollStep, cx: &mut Context<'_, Self>) {
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset();
        let tabs: Vec<(f32, f32)> = (0..self.scroll.children_count())
            .filter_map(|index| self.scroll.bounds_for_item(index))
            .map(|tab| {
                (
                    f32::from(tab.left() - viewport.left()),
                    f32::from(tab.size.width),
                )
            })
            .collect();
        let target = step_offset(
            &tabs,
            f32::from(viewport.size.width),
            f32::from(offset.x),
            f32::from(self.scroll.max_offset().x),
            step,
            FADE_WIDTH,
        );
        if (target - f32::from(offset.x)).abs() > f32::EPSILON {
            self.scroll.set_offset(point(px(target), offset.y));
            cx.notify();
        }
    }
}

impl Render for ChatTabStripView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("ChatTabStripView");
        let rem = window.rem_size();
        let Some(panel) = self.panel.upgrade() else {
            return div().into_any_element();
        };
        let strip = cx.weak_entity();
        let cx: &App = cx;
        let this = panel.read(cx);
        // Above the chat of the AI workspace, the tabs always keep to one row.
        let fullscreen = this.is_fullscreen();
        let compact = fullscreen || this.state.config.chat_tabs.is_compact();
        let sessions = this.visible_agent_sessions(cx);
        let active_chat = this.state.active_chat_id.clone();
        let overflows = self.overflows.get();

        let reveal = if compact && self.revealed_chat != active_chat {
            self.revealed_chat.clone_from(&active_chat);
            sessions
                .iter()
                .position(|session| Some(&session.chat_id) == active_chat.as_ref())
        } else {
            if !compact {
                self.revealed_chat = None;
            }
            None
        };
        let fades = if compact && overflows {
            EdgeFades::new(
                f32::from(self.scroll.offset().x),
                f32::from(self.scroll.max_offset().x),
            )
        } else {
            EdgeFades::default()
        };

        let tabs = sessions
            .iter()
            .map(|session| this.render_agent_session_tab(session, false, false, rem, cx));
        let row = self.render_row(compact, tabs);

        let background = if fullscreen {
            cx.theme().background
        } else {
            cx.theme().sidebar
        };
        let tabs_area = div()
            .relative()
            .flex_1()
            .min_w_0()
            .when(compact, Styled::h_full)
            .child(row)
            .when(fades.left, |area| area.child(edge_fade(true, background)))
            .when(fades.right, |area| area.child(edge_fade(false, background)));

        let scroll_buttons = compact && overflows;
        let shown = Shown {
            compact,
            overflows,
            fades,
            reveal,
        };
        div()
            .id("dock-session-tab-strip")
            .relative()
            .flex()
            .flex_row()
            .gap(rems(TAB_GAP_REMS))
            .w_full()
            .map(|strip| {
                if compact {
                    strip.size_full().items_center()
                } else {
                    strip.items_start()
                }
            })
            .when(scroll_buttons, |row| {
                row.child(render_scroll_button(&strip, ScrollStep::Back, fades.left))
            })
            .child(tabs_area)
            .when(scroll_buttons, |row| {
                row.child(render_scroll_button(
                    &strip,
                    ScrollStep::Forward,
                    fades.right,
                ))
            })
            .when(overflows && !fullscreen, |row| {
                row.child(render_layout_toggle(this, compact))
            })
            .child(
                canvas(self.measure(shown), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            )
            .into_any_element()
    }
}

/// Chevron that expands the Compact row or collapses the Expanded strip.
fn render_layout_toggle(panel: &AgentPanelView, compact: bool) -> impl IntoElement {
    let (icon, tooltip) = if compact {
        (
            LucideIcon::ChevronDown,
            tr!("agents.tab_strip.show_all_chats"),
        )
    } else {
        (
            LucideIcon::ChevronUp,
            tr!("agents.tab_strip.show_chats_in_one_row"),
        )
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(rems(ROW_HEIGHT_REMS))
        .child(
            Button::new("dock-session-tabs-layout")
                .xsmall()
                .ghost()
                .icon(Icon::new(icon).xsmall())
                .tooltip(tooltip)
                .on_click(panel.workspace_listener(|this, _, _, cx| {
                    this.toggle_agent_chat_tabs_compact(cx);
                })),
        )
}

/// Arrow that pages the Compact row; disabled while no tab is hidden on its side.
fn render_scroll_button(
    strip: &WeakEntity<ChatTabStripView>,
    step: ScrollStep,
    enabled: bool,
) -> impl IntoElement {
    let (id, icon, tooltip) = match step {
        ScrollStep::Back => (
            "dock-session-tabs-back",
            LucideIcon::ChevronLeft,
            tr!("agents.tab_strip.scroll_chats_left"),
        ),
        ScrollStep::Forward => (
            "dock-session-tabs-forward",
            LucideIcon::ChevronRight,
            tr!("agents.tab_strip.scroll_chats_right"),
        ),
    };
    let strip = strip.clone();
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(rems(ROW_HEIGHT_REMS))
        .debug_selector(|| id.into())
        .child(
            Button::new(id)
                .xsmall()
                .ghost()
                .icon(Icon::new(icon).xsmall())
                .tooltip(tooltip)
                .disabled(!enabled)
                .on_click(move |_, _, cx| {
                    let _ = strip.update(cx, |strip, cx| strip.scroll_tabs(step, cx));
                }),
        )
}

/// A fade from the dock background over the left or right edge of the scrolled row.
fn edge_fade(left: bool, background: Hsla) -> impl IntoElement {
    // GPUI angles: 90° runs left to right, 270° right to left; the first stop is the edge.
    let angle = if left { 90.0 } else { 270.0 };
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(FADE_WIDTH))
        .map(|fade| if left { fade.left_0() } else { fade.right_0() })
        .bg(linear_gradient(
            angle,
            linear_color_stop(background, 0.0),
            linear_color_stop(background.opacity(0.0), 1.0),
        ))
}
