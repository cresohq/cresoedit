//! Window options and helpers for custom-titlebar window dragging.
//!
//! CresoEdit uses [`gpui_kit::component::TitleBar::window_options`], which sets
//! `app_owns_titlebar_drag: true`. `AppKit` therefore never moves the window from the
//! titlebar region — the UI must call [`gpui_kit::Window::start_window_move`] on
//! dedicated drag hit-targets (empty tab-bar space, traffic-light spacer, left-panel
//! top strip). On Linux the app's own title bar ([`crate::title_bar`]) is the main drag area.

use gpui_kit::component::TitleBar;
use gpui_kit::{
    InteractiveElement, IntoElement, MouseButton, Styled, WindowControlArea, WindowDecorations,
    WindowOptions, div, px,
};

/// Application id of the windows on Linux: the Wayland `app_id` and the X11 `WM_CLASS`. It is
/// the name of `cresoedit.desktop`, which lets the desktop match windows to the launcher.
pub(crate) const LINUX_APP_ID: &str = "cresoedit";

/// Whether the window has macOS traffic lights in its top-left corner. Elsewhere the window
/// buttons live in the app's own title bar ([`crate::title_bar`]) and nothing is reserved.
pub(crate) const fn has_traffic_lights() -> bool {
    cfg!(target_os = "macos")
}

/// The options every editor window starts from: no system title bar, the app moves the window
/// itself. Linux additionally asks for client-side decorations; a desktop that cannot provide
/// them answers with its own title bar, which the app then leaves alone.
pub(crate) fn base_window_options() -> WindowOptions {
    let mut options = TitleBar::window_options();
    if !cfg!(target_os = "macos") {
        options.window_decorations = Some(WindowDecorations::Client);
        options.app_id = Some(String::from(LINUX_APP_ID));
    }
    options
}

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
