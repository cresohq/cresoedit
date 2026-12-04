//! Per-window interface zoom (`AppConfig::ui_scale`) applied as the window's rem size.
//!
//! gpui-component's `Root` resets `window.rem_size` to the global `Theme::font_size` every
//! time it renders. Re-applying the zoom from a view's `render` is not enough: retained views
//! are only rendered when they change, so overlays such as tooltips would alternate between
//! the zoomed and the unzoomed size. [`WindowUiScale`] is a root plugin registered after
//! gpui-component's, so its `prepare` runs right after that reset on every root render.

use std::collections::HashMap;

use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::{
    App, Context, Global, IntoElement, Pixels, Render, Subscription, Window, WindowId, div, px,
};

/// Rem size at 100% interface zoom.
pub(crate) const BASE_REM_SIZE_PX: f32 = 16.0;

/// The rem size for an interface zoom factor.
pub(crate) fn rem_for_scale(scale: f32) -> Pixels {
    px(BASE_REM_SIZE_PX * scale)
}

/// Interface zoom per window; windows without an entry use 100%.
#[derive(Debug, Default)]
struct WindowScales(HashMap<WindowId, f32>);

impl WindowScales {
    fn get(&self, window: WindowId) -> f32 {
        self.0
            .get(&window)
            .copied()
            .unwrap_or(creso_core::DEFAULT_UI_SCALE)
    }

    /// Stores `scale` and reports whether it changed.
    fn set(&mut self, window: WindowId, scale: f32) -> bool {
        self.0.insert(window, scale) != Some(scale)
    }

    fn remove(&mut self, window: WindowId) {
        self.0.remove(&window);
    }
}

struct UiScaleState {
    scales: WindowScales,
    _window_closed: Subscription,
}

impl Global for UiScaleState {}

/// Registers the root plugin. Call after `gpui_kit::init` so it runs after `Root`'s reset.
pub(crate) fn init(cx: &mut App) {
    let window_closed = cx.on_window_closed(|cx, window| {
        if cx.has_global::<UiScaleState>() {
            cx.global_mut::<UiScaleState>().scales.remove(window);
        }
    });
    cx.set_global(UiScaleState {
        scales: WindowScales::default(),
        _window_closed: window_closed,
    });
    Root::register_plugin::<WindowUiScale>(cx, |_, _| WindowUiScale);
}

/// Sets this window's interface zoom and redraws it when the zoom changed.
pub(crate) fn apply(scale: f32, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let changed =
        cx.has_global::<UiScaleState>() && cx.global_mut::<UiScaleState>().scales.set(id, scale);
    window.set_rem_size(rem_for_scale(scale));
    if changed {
        // Retained views keep the layout of the old rem size until the window is redrawn.
        window.refresh();
    }
}

/// Root plugin that re-applies the window's interface zoom on every root render.
pub(crate) struct WindowUiScale;

impl RootPlugin for WindowUiScale {
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let scale = cx
            .try_global::<UiScaleState>()
            .map_or(creso_core::DEFAULT_UI_SCALE, |state| {
                state.scales.get(window.window_handle().window_id())
            });
        window.set_rem_size(rem_for_scale(scale));
    }

    fn has_open_layers(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for WindowUiScale {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rem_follows_scale() {
        assert_eq!(rem_for_scale(1.0), px(16.0));
        assert_eq!(rem_for_scale(1.25), px(20.0));
    }

    #[test]
    fn scales_are_per_window_and_default_to_base() {
        let mut scales = WindowScales::default();
        let a = WindowId::from(1);
        let b = WindowId::from(2);
        assert!(scales.set(a, 1.5));
        assert!(!scales.set(a, 1.5));
        assert!((scales.get(a) - 1.5).abs() < f32::EPSILON);
        assert!((scales.get(b) - creso_core::DEFAULT_UI_SCALE).abs() < f32::EPSILON);
        scales.remove(a);
        assert!((scales.get(a) - creso_core::DEFAULT_UI_SCALE).abs() < f32::EPSILON);
    }
}
