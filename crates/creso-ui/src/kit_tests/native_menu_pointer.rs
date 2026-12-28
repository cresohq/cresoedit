//! Tests of `Window::sync_mouse_position` in `kit/creso-kit-engine`, which the macOS native menu
//! (`kit/creso-kit-component`, `native_menu/macos.rs`) calls when its tracking loop returns.
//!
//! The system menu loop takes the mouse moves, so without it the window keeps hit testing at the
//! right-click position: after Duplicate inserted rows above it, the Explorer row that moved under
//! that stale position painted hovered, which looks exactly like a selected row.

use creso_kit::{
    Context, InteractiveElement as _, IntoElement, Modifiers, Render, Styled as _, TestAppContext,
    Window, div, point, px,
};

struct Rows;

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().id("rows").size_full()
    }
}

#[creso_kit::test]
fn the_pointer_is_read_again_from_the_platform_window(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Rows);
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // The right-click that opened the menu was the last pointer event the window saw.
    let right_click = point(px(40.0), px(60.0));
    cx.simulate_mouse_move(right_click, None, Modifiers::default());
    assert_eq!(cx.update(|window, _| window.mouse_position()), right_click);

    // The test platform window reports its pointer at the origin, standing in for wherever the
    // pointer really is after the menu closed.
    let after_menu = cx.update(|window, _| {
        window.sync_mouse_position();
        window.mouse_position()
    });
    assert_eq!(after_menu, point(px(0.0), px(0.0)));
}
