//! Holds wheel scrolling back while a row the timeline laid out has a provisional height.
//!
//! The list scrolls by the heights it has stored. A row whose Markdown body is still parsing
//! keeps a provisional, too short height, so a wheel step that crosses it lands by that height
//! and jumps once the row measures its real one. While the last layout had such a row, vertical
//! wheel steps over the timeline are held back; the first layout without one applies them in a
//! single step, by the real heights. Holding never lasts longer than [`HOLD_LIMIT`], so a parse
//! that never lands cannot stop scrolling. With every row ready, which is the usual case, the
//! guard only compares a flag per wheel event.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use creso_kit::{
    App, DispatchPhase, IntoElement, ListState, Pixels, ScrollEvent, Styled, Window, canvas, px,
};

/// How long wheel steps are held back at most before they scroll by the provisional heights.
pub(super) const HOLD_LIMIT: Duration = Duration::from_millis(300);

/// The line height the list converts line-based wheel deltas with.
const WHEEL_LINE_HEIGHT: Pixels = px(20.0);

/// Whether wheel steps are held back, and how far they would have scrolled.
#[derive(Debug, Default)]
pub(super) struct HoldState {
    /// Whether the list reported a row as not ready in the layout under way.
    layout_unready: bool,
    /// Whether the last finished layout had a row that was not ready.
    unready: bool,
    /// The vertical wheel distance held back (positive scrolls up, as in `ScrollEvent`).
    held: Pixels,
    /// When the first held step arrived.
    since: Option<Instant>,
    /// Holding ran past [`HOLD_LIMIT`]: steps pass until a layout has every row ready.
    gave_up: bool,
}

impl HoldState {
    /// The list reported a row of the layout under way as not ready.
    pub(super) const fn note_unready(&mut self) {
        self.layout_unready = true;
    }

    /// Ends a layout. Returns the distance held back, once it can be scrolled.
    pub(super) fn finish_layout(&mut self) -> Option<Pixels> {
        self.unready = std::mem::take(&mut self.layout_unready);
        if !self.unready {
            self.gave_up = false;
        } else if !self.gave_up {
            return None;
        }
        self.since = None;
        let held = std::mem::take(&mut self.held);
        (held != px(0.0)).then_some(held)
    }

    /// Whether to hold back a vertical wheel step of `delta_y` that arrives at `now`.
    pub(super) fn hold(&mut self, delta_y: Pixels, now: Instant) -> bool {
        if !self.unready || self.gave_up || delta_y == px(0.0) {
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if now.saturating_duration_since(since) >= HOLD_LIMIT {
            self.gave_up = true;
            return false;
        }
        self.held += delta_y;
        true
    }
}

/// The hold state a timeline shares with its list's readiness check and its guard element.
#[derive(Clone, Default)]
pub(super) struct ScrollGuard(Rc<RefCell<HoldState>>);

impl ScrollGuard {
    pub(super) fn note_unready(&self) {
        self.0.borrow_mut().note_unready();
    }

    /// An invisible element over the timeline, drawn after its list: it ends the list's layout
    /// and holds back wheel steps while that layout had a row that was not ready. `after_layout`
    /// runs once the list is laid out.
    pub(super) fn element<F: FnOnce(&ListState, &Window, &App) + 'static>(
        &self,
        list: ListState,
        after_layout: F,
    ) -> impl IntoElement + use<F> {
        let prepaint_guard = self.clone();
        let paint_guard = self.clone();
        canvas(
            move |_, window, cx| {
                after_layout(&list, window, cx);
                if let Some(held) = prepaint_guard.0.borrow_mut().finish_layout() {
                    // After this draw: the list scrolls by the heights it measured in it.
                    let view = window.current_view();
                    window.defer(cx, move |_, cx| {
                        list.scroll_by(-held);
                        cx.notify(view);
                    });
                }
            },
            move |bounds, (), window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || !bounds.contains(&event.position) {
                        return;
                    }
                    let delta = event.delta.pixel_delta(WHEEL_LINE_HEIGHT);
                    // Horizontal steps belong to wide tables and code blocks.
                    if delta.y.abs() < delta.x.abs() {
                        return;
                    }
                    let now = cx.background_executor().now();
                    if paint_guard.0.borrow_mut().hold(delta.y, now) {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

#[cfg(test)]
mod tests;
