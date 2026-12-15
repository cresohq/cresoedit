//! Several extensions at once: a grid tab beside a visible status view, and the same extension
//! in two windows.
use gpui_kit::AnyWindowHandle;

use super::extension_fixture::{Extension, Fixture, wait};
use super::extension_steps::stop_and_wait;
use super::*;
use crate::workspace::CresoWorkspace;

fn label(h: &Harness, cx: &TestAppContext) -> Option<usize> {
    h.read_workspace(cx, |ws, _| {
        ws.extensions
            .perf_label()
            .and_then(|s| s.parse::<usize>().ok())
    })
}

fn settled(h: &Harness, cx: &TestAppContext, top: u64) -> bool {
    h.read_workspace(cx, |ws, cx| {
        ws.extensions
            .perf_grid()
            .is_some_and(|v| v.read(cx).settled(top, 1))
    })
}

fn scroll(window: AnyWindowHandle, cx: &TestAppContext) {
    VisualTestContext::from_window(window, cx).simulate_event(ScrollEvent {
        position: point(px(500.0), px(300.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-1280.0))),
        ..ScrollEvent::default()
    });
}

/// Scrolls a CSV grid page by page while a second extension refreshes its status item after
/// every page.
#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_a_grid_beside_a_status_view(cx: &mut TestAppContext) {
    let _fixture = Fixture::install(&[Extension::Tables, Extension::Status]);
    let name = "scrolling_a_grid_beside_a_status_view";
    let h = Harness::boot(name, OpenFile::Grid, cx);
    wait(cx, "grid and status", || {
        settled(&h, cx, 0) && label(&h, cx).is_some()
    });
    h.focus_editor(cx);
    let counts = h.measure(cx, |cx, window| {
        for step in 1..=10 {
            let before = label(&h, cx);
            scroll(window, cx);
            h.update_workspace(cx, |ws, _, cx| {
                crate::workspace::custom_editor::perf::refresh(ws, cx);
            });
            wait(cx, "page and status", || {
                settled(&h, cx, step * 64) && label(&h, cx) > before
            });
        }
    });
    stop_and_wait(&h, cx, &["creso.tables", "test.status"]);
    check(name, &counts);
}

fn read_in<R>(
    window: AnyWindowHandle,
    cx: &TestAppContext,
    read: impl FnOnce(&CresoWorkspace, &gpui_kit::App) -> R,
) -> Option<R> {
    let result = cx.update(|cx| {
        window.update(cx, |_, window, cx| {
            let view = gpui_kit::base::Root::read(window, cx).view().clone();
            view.downcast::<CresoWorkspace>()
                .ok()
                .map(|workspace| read(workspace.read(cx), cx))
        })
    });
    result.ok().flatten()
}

fn settled_in(window: AnyWindowHandle, cx: &TestAppContext, top: u64) -> bool {
    read_in(window, cx, |ws, cx| {
        ws.extensions
            .perf_grid()
            .is_some_and(|v| v.read(cx).settled(top, 1))
    })
    .unwrap_or(false)
}

/// Scrolls the same CSV file in two windows, page by page in turn. Both windows use one
/// extension, each with its own session.
#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_a_grid_in_two_windows(cx: &mut TestAppContext) {
    let _fixture = Fixture::install(&[Extension::Tables]);
    let name = "scrolling_a_grid_in_two_windows";
    let h = Harness::boot(name, OpenFile::Grid, cx);
    wait(cx, "first grid", || settled(&h, cx, 0));
    let path = h.read_workspace(cx, |ws, cx| {
        ws.extensions
            .perf_grid()
            .map(|view| view.read(cx).perf_path())
    });
    assert!(path.is_some(), "no grid path");
    let path = path.unwrap_or_default();
    cx.update(crate::app_state::open_new_empty_window);
    cx.run_until_parked();
    let second = cx.windows().into_iter().find(|w| *w != h.window);
    assert!(second.is_some(), "the second window did not open");
    let Some(second) = second else {
        return;
    };
    let opened = cx.update(|cx| {
        second.update(cx, |_, window, cx| {
            let view = gpui_kit::base::Root::read(window, cx).view().clone();
            if let Ok(workspace) = view.downcast::<CresoWorkspace>() {
                workspace.update(cx, |ws, cx| {
                    ws.open_file_at_location(path, 1, 1, window, cx);
                });
            }
        })
    });
    assert!(opened.is_ok(), "the second window closed");
    wait(cx, "second grid", || settled_in(second, cx, 0));
    let counts = h.measure(cx, |cx, window| {
        for step in 1..=5 {
            scroll(window, cx);
            wait(cx, "first page", || settled(&h, cx, step * 64));
            scroll(second, cx);
            wait(cx, "second page", || settled_in(second, cx, step * 64));
        }
    });
    let running = read_in(second, cx, |ws, _| ws.extensions.perf_running());
    assert_eq!(running, Some(1), "each window runs its own session");
    cx.update(|cx| {
        second.update(cx, |_, window, cx| {
            let view = gpui_kit::base::Root::read(window, cx).view().clone();
            if let Ok(workspace) = view.downcast::<CresoWorkspace>() {
                workspace.update(cx, |ws, _| {
                    ws.extensions.stop_perf_extensions(&["creso.tables"]);
                });
            }
        })
    })
    .ok();
    wait(cx, "the second window's process to exit", || {
        read_in(second, cx, |ws, _| ws.extensions.perf_running()) == Some(0)
    });
    stop_and_wait(&h, cx, &["creso.tables"]);
    check(name, &counts);
}
