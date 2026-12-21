//! Tests of the popup fallback patch in `vendor/gpui-fast` (`present_popups`) and
//! `vendor/gpui-fast-linux` (`popup_host/x11.rs`, #589).
//!
//! On X11 a submenu that reaches past the window is shown in a popup window of its own. When the
//! driver rejects that window's surface, the host has no room for popups any more, and the frame
//! is drawn again at once with the submenu inside the window instead of leaving it unshown.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{
    Bounds, Context, IntoElement, ParentElement as _, Pixels, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, anchored, canvas, deferred, div, point, px, size,
};

const MENU_HEIGHT: f32 = 200.;

/// A menu attached near the window's bottom edge, which only fits past the window.
struct LowMenu {
    /// The menu's bounds in the window, as last laid out.
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Render for LowMenu {
    fn render(&mut self, window: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        let attach = window.viewport_size().height - px(40.);
        let bounds = self.bounds.clone();
        div().size_full().child(
            deferred(
                anchored().position(point(px(20.), attach)).child(
                    div()
                        .w(px(100.))
                        .h(px(MENU_HEIGHT))
                        .bg(gpui_kit::red())
                        .child(
                            canvas(
                                move |laid_out, _, _| bounds.set(Some(laid_out)),
                                |_, (), _, _| {},
                            )
                            .size_full(),
                        ),
                ),
            )
            .beyond_window(),
        )
    }
}

fn low_menu(
    cx: &mut TestAppContext,
    popup_windows_fail: bool,
) -> (&mut VisualTestContext, Rc<Cell<Option<Bounds<Pixels>>>>) {
    let bounds = Rc::new(Cell::new(None));
    let menu_bounds = bounds.clone();
    let (_, cx) = cx.add_window_view(move |window, _| {
        window.simulate_popup_room(Some(Bounds::new(
            point(px(-500.), px(-500.)),
            size(px(4000.), px(4000.)),
        )));
        if popup_windows_fail {
            window.simulate_popup_windows_failing();
        }
        LowMenu {
            bounds: menu_bounds,
        }
    });
    (cx, bounds)
}

/// Draws and presents one frame; returns whether the window asked to be drawn again.
fn frame(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.simulate_present()
    })
}

fn menu_bottom_and_viewport(
    cx: &mut VisualTestContext,
    bounds: &Cell<Option<Bounds<Pixels>>>,
) -> (Pixels, Pixels) {
    let Some(menu) = bounds.get() else {
        panic!("the menu was not drawn");
    };
    (
        menu.bottom(),
        cx.update(|window, _| window.viewport_size().height),
    )
}

#[gpui_kit::test]
fn a_menu_past_the_window_is_shown_in_a_popup(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (cx, bounds) = low_menu(cx, false);
    assert!(!frame(cx), "a shown popup needs no second frame");
    assert_eq!(cx.update(|window, _| window.simulated_popups_shown()), 1);
    let (bottom, viewport) = menu_bottom_and_viewport(cx, &bounds);
    assert!(bottom > viewport, "the menu reaches past the window");
}

#[gpui_kit::test]
fn a_popup_window_that_fails_leaves_the_menu_in_the_window(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (cx, bounds) = low_menu(cx, true);
    assert!(
        frame(cx),
        "the frame is drawn again once the popup could not be shown"
    );
    assert!(!frame(cx), "the second frame settles");
    assert_eq!(cx.update(|window, _| window.simulated_popups_shown()), 0);
    let (bottom, viewport) = menu_bottom_and_viewport(cx, &bounds);
    assert!(
        bottom <= viewport,
        "the menu fits in the window ({bottom:?} > {viewport:?})"
    );
}
