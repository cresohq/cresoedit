//! Helpers for custom-titlebar window dragging.
//!
//! CresoEdit uses [`gpui_kit::component::TitleBar::window_options`], which sets
//! `app_owns_titlebar_drag: true`. `AppKit` therefore never moves the window from the
//! titlebar region — the UI must call [`gpui_kit::Window::start_window_move`] on
//! dedicated drag hit-targets (empty tab-bar space, traffic-light spacer, left-panel
//! top strip).

use gpui_kit::{InteractiveElement, IntoElement, MouseButton, Styled, WindowControlArea, div, px};

/// Horizontal inset reserved for macOS traffic lights in the editor tab bar.
pub(crate) const TRAFFIC_LIGHT_INSET: f32 = 76.0;

/// Height of the drag strip above left-edge panels (sidebar / agent dock).
pub(crate) const LEFT_PANEL_DRAG_STRIP_HEIGHT: f32 = 30.0;

/// Empty flex stretch used inside tab / top bars as a window-drag hit-target.
pub(crate) fn window_drag_flex_fill(id: impl Into<gpui_kit::ElementId>) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .h_full()
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |_, window, _| {
            window.start_window_move();
        })
}

/// Fixed-height strip used as the drag handle above left-edge side panels.
pub(crate) fn left_panel_drag_strip(id: impl Into<gpui_kit::ElementId>) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .flex_shrink_0()
        .h(px(LEFT_PANEL_DRAG_STRIP_HEIGHT))
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |_, window, _| {
            window.start_window_move();
        })
}

/// Spacer next to traffic lights that also acts as a drag handle.
pub(crate) fn traffic_light_drag_spacer() -> impl IntoElement {
    div()
        .id("traffic-light-drag-spacer")
        .w(px(TRAFFIC_LIGHT_INSET))
        .h_full()
        .flex_shrink_0()
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |_, window, _| {
            window.start_window_move();
        })
}
