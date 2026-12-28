//! Steps shared by the scenarios of extension tabs and their processes.
use creso_kit::{TestAppContext, VisualTestContext, point, px};

use super::super::fixture::{Harness, swipe};
use super::extension_fixture::wait;

/// Whether the extension tab of `harness` shows its rows from `top` on, answered.
pub(super) fn rows_ready(harness: &Harness, cx: &TestAppContext, top: u64) -> bool {
    harness.read_workspace(cx, |ws, cx| {
        ws.extensions
            .perf_grid()
            .is_some_and(|view| view.read(cx).rows_ready(top))
    })
}

/// The first visible row of the extension tab, and how often its content changed.
pub(super) fn position(harness: &Harness, cx: &TestAppContext) -> (u64, u64) {
    harness.read_workspace(cx, |ws, cx| {
        ws.extensions.perf_grid().map_or((0, 0), |view| {
            let view = view.read(cx);
            (view.first_row(), view.content_revision())
        })
    })
}

/// Scrolls the extension tab down by 64 rows of 20 pixels and waits for the rows to arrive.
pub(super) fn scroll_page(harness: &Harness, cx: &TestAppContext) {
    let (before, _) = position(harness, cx);
    VisualTestContext::from_window(harness.window, cx)
        .simulate_event(swipe(point(px(500.0), px(300.0)), 1280.0));
    wait(cx, "the scroll", || position(harness, cx).0 > before);
    let (top, _) = position(harness, cx);
    wait(cx, "the rows", || rows_ready(harness, cx, top));
}

/// Types `text` into the extension tab and waits until the extension answered the edit.
pub(super) fn type_and_wait(harness: &Harness, cx: &mut TestAppContext, text: &str) {
    let (top, before) = position(harness, cx);
    cx.simulate_input(harness.window, text);
    wait(cx, "the edit", || {
        position(harness, cx).1 > before && rows_ready(harness, cx, top)
    });
}

/// Stops the sessions of `ids` and waits until no extension process of the window is left.
pub(super) fn stop_and_wait(harness: &Harness, cx: &TestAppContext, ids: &[&str]) {
    harness.update_workspace(cx, |ws, _, _| ws.extensions.stop_perf_extensions(ids));
    wait(cx, "the extension processes to exit", || {
        harness.read_workspace(cx, |ws, _| ws.extensions.perf_running()) == 0
    });
}
