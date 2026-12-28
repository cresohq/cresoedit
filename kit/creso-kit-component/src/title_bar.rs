// Modified for creso-kit; see kit/ORIGIN.md.
use gpui::{Pixels, TitlebarOptions, WindowOptions, px};

pub const TITLE_BAR_HEIGHT: Pixels = px(34.);

/// The window options of a window that draws its own title bar.
pub struct TitleBar;

impl TitleBar {
    /// Returns the title bar options of a window that draws its own title bar.
    fn title_bar_options() -> TitlebarOptions {
        TitlebarOptions {
            title: None,
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(px(9.0), px(9.0))),
        }
    }

    /// Returns the default window options of a window that draws its own title
    /// bar, so that it owns dragging and double clicking itself.
    pub fn window_options() -> WindowOptions {
        WindowOptions {
            titlebar: Some(Self::title_bar_options()),
            // The title bar draws itself and moves the window via `start_window_move`,
            // so AppKit must not treat it as a system window-move region. Otherwise macOS
            // handles title bar double clicks on its own (in addition to `on_double_click`
            // below) and delays title bar clicks while disambiguating double clicks.
            app_owns_titlebar_drag: true,
            ..Default::default()
        }
    }
}
