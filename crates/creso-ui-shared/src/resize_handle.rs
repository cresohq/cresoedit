//! Resize handles for the side docks that follow the pointer without a GPUI drag.
//!
//! A GPUI drag (`on_drag` / `on_drag_move`) redraws the whole window on every mouse move so
//! its drag preview can follow the cursor, and such a refreshed frame bypasses every retained
//! view: the file tree, the terminal, every chat row. Resizing a dock that way rebuilt the
//! whole window per mouse move. These handles capture the pointer instead and only change the
//! size, so a frame renders just the views whose size changed.

use std::cell::Cell;
use std::rc::Rc;

use creso_kit::{
    App, Axis, CursorStyle, DispatchPhase, ElementId, Hitbox, HitboxBehavior, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Styled, Window, canvas, div, px,
};

/// Applies a press's start size plus the pointer's travel since the press, in window pixels.
type ResizeFn = Box<dyn Fn(f32, f32, &mut Window, &mut App)>;

/// What a handle changes, in logical pixels along its axis.
pub struct ResizeCallbacks {
    /// The size when the press starts.
    pub start: Box<dyn Fn(&App) -> f32>,
    /// Applies `start` plus the pointer's travel since the press, in window pixels.
    pub resize: ResizeFn,
    /// Called once on release.
    pub end: Box<dyn Fn(&mut App)>,
}

impl std::fmt::Debug for ResizeCallbacks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResizeCallbacks").finish_non_exhaustive()
    }
}

/// A press in progress: where it started and the size at that moment.
#[derive(Clone, Copy)]
struct Press {
    origin: Point<Pixels>,
    start: f32,
}

type PressState = Rc<Cell<Option<Press>>>;

/// A 6px handle with a 1px line. `axis` is the direction it resizes in: `Horizontal` for a
/// column (dragged sideways), `Vertical` for a row.
pub fn resize_handle(
    id: &'static str,
    axis: Axis,
    border_color: Hsla,
    accent_color: Hsla,
    callbacks: ResizeCallbacks,
) -> impl IntoElement {
    let callbacks = Rc::new(callbacks);
    let base = div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .hover(move |s| s.bg(accent_color.opacity(0.25)));
    let (base, line) = match axis {
        Axis::Horizontal => (
            base.w(px(6.0)).h_full().cursor_col_resize(),
            div().w(px(1.0)).h_full().bg(border_color),
        ),
        Axis::Vertical => (
            base.h(px(6.0)).w_full().cursor_row_resize(),
            div().h(px(1.0)).w_full().bg(border_color),
        ),
    };
    let base = base.debug_selector(|| id.into());
    base.child(line).child(
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                paint_listeners(id, axis, &hitbox, &callbacks, window);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

fn paint_listeners(
    id: &'static str,
    axis: Axis,
    hitbox: &Hitbox,
    callbacks: &Rc<ResizeCallbacks>,
    window: &mut Window,
) {
    let press: PressState = window.with_global_id(ElementId::from(id), |global_id, window| {
        window.with_element_state(global_id, |state: Option<PressState>, _| {
            let state = state.unwrap_or_default();
            (state.clone(), state)
        })
    });
    // Captured during a press, so the cursor stays while the pointer outruns the handle.
    let cursor = match axis {
        Axis::Horizontal => CursorStyle::ResizeLeftRight,
        Axis::Vertical => CursorStyle::ResizeUpDown,
    };
    window.set_cursor_style(cursor, hitbox);

    window.on_mouse_event({
        let (press, callbacks, hitbox) = (press.clone(), callbacks.clone(), hitbox.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !hitbox.is_hovered(window)
            {
                return;
            }
            press.set(Some(Press {
                origin: event.position,
                start: (callbacks.start)(cx),
            }));
            window.capture_pointer(hitbox.id);
            window.prevent_default();
            cx.stop_propagation();
        }
    });
    window.on_mouse_event({
        let (press, callbacks) = (press.clone(), callbacks.clone());
        move |event: &MouseMoveEvent, phase, window, cx| {
            let Some(current) = press.get().filter(|_| phase == DispatchPhase::Capture) else {
                return;
            };
            if event.pressed_button != Some(MouseButton::Left) {
                // Released outside the window.
                press.set(None);
                window.release_pointer();
                (callbacks.end)(cx);
                return;
            }
            let travel = pointer_travel(axis, current.origin, event.position);
            (callbacks.resize)(current.start, travel, window, cx);
            cx.stop_propagation();
        }
    });
    window.on_mouse_event({
        let callbacks = callbacks.clone();
        move |_: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && press.take().is_some() {
                (callbacks.end)(cx);
            }
        }
    });
}

/// How far the pointer moved along `axis` since `origin`, in window pixels.
fn pointer_travel(axis: Axis, origin: Point<Pixels>, position: Point<Pixels>) -> f32 {
    match axis {
        Axis::Horizontal => f32::from(position.x - origin.x),
        Axis::Vertical => f32::from(position.y - origin.y),
    }
}

/// The new logical size of a panel whose handle moved `travel` window pixels from a press at
/// size `start`.
///
/// `grows_with_travel` is true when moving right (or down) makes the panel
/// larger, as for a dock on the left.
pub fn resized(start: f32, travel: f32, grows_with_travel: bool, ui_scale: f32) -> f32 {
    let travel = travel / ui_scale.max(0.5);
    if grows_with_travel {
        start + travel
    } else {
        start - travel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use creso_kit::point;

    #[test]
    fn travel_follows_the_axis() {
        let origin = point(px(100.0), px(50.0));
        let moved = point(px(130.0), px(40.0));
        assert!((pointer_travel(Axis::Horizontal, origin, moved) - 30.0).abs() < f32::EPSILON);
        assert!((pointer_travel(Axis::Vertical, origin, moved) + 10.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_left_dock_grows_to_the_right_and_a_right_dock_to_the_left() {
        assert!((resized(300.0, 40.0, true, 1.0) - 340.0).abs() < f32::EPSILON);
        assert!((resized(300.0, 40.0, false, 1.0) - 260.0).abs() < f32::EPSILON);
    }

    #[test]
    fn travel_is_divided_by_the_interface_zoom() {
        assert!((resized(300.0, 40.0, true, 2.0) - 320.0).abs() < f32::EPSILON);
        // A zoom below the floor is treated as the floor.
        assert!((resized(300.0, 10.0, true, 0.1) - 320.0).abs() < f32::EPSILON);
    }
}
