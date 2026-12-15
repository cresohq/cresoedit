//! Real SDK processes in the harness's temporary add-on store.
use super::extension_fixture::{Extension, Fixture, wait};
use super::*;

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_unused_extension(cx: &mut TestAppContext) {
    let _fixture = Fixture::install(&[Extension::Tables]);
    let name = "typing_unused_extension";
    let h = Harness::boot(name, OpenFile::Main, cx);
    assert_eq!(
        h.read_workspace(cx, |ws, _| ws.extensions.perf_editors()),
        (true, 0)
    );
    let counts = h.measure(cx, type_characters);
    assert_eq!(
        h.read_workspace(cx, |ws, _| ws.extensions.perf_editors()),
        (true, 0)
    );
    check(name, &counts);
    if !super::super::baseline::update_requested() {
        check("typing_single_pane", &counts);
    }
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_status_extension(cx: &mut TestAppContext) {
    let _fixture = Fixture::install(&[Extension::Status]);
    let name = "typing_status_extension";
    let h = Harness::boot(name, OpenFile::Main, cx);
    let label = |cx: &TestAppContext| {
        h.read_workspace(cx, |ws, _| {
            ws.extensions
                .perf_label()
                .and_then(|s| s.parse::<usize>().ok())
        })
    };
    wait(cx, "first status", || label(cx).is_some());
    let counts = h.measure(cx, |cx, window| {
        for _ in 0..STEPS {
            let before = label(cx);
            cx.simulate_input(window, "a");
            h.update_workspace(cx, |ws, _, cx| {
                crate::workspace::custom_editor::perf::refresh(ws, cx);
            });
            wait(cx, "status refresh", || label(cx) > before);
        }
    });
    h.update_workspace(cx, |ws, _, _| ws.extensions.stop_perf_views());
    assert!(h.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check(name, &counts);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_extension_grid(cx: &mut TestAppContext) {
    grid(cx, false);
}
#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn editing_extension_grid(cx: &mut TestAppContext) {
    grid(cx, true);
}

fn grid(cx: &mut TestAppContext, edit: bool) {
    let _fixture = Fixture::install(&[Extension::Tables]);
    let name = if edit {
        "editing_extension_grid"
    } else {
        "scrolling_extension_grid"
    };
    let h = Harness::boot(name, OpenFile::Grid, cx);
    let settled = |cx: &TestAppContext, top, revision| {
        h.read_workspace(cx, |ws, cx| {
            ws.extensions
                .perf_grid()
                .is_some_and(|v| v.read(cx).settled(top, revision))
        })
    };
    wait(cx, "grid open", || settled(cx, 0, 1));
    h.focus_editor(cx);
    let counts = h.measure(cx, |cx, window| {
        for step in 1..=10 {
            if edit {
                cx.simulate_keystrokes(window, "down a");
                cx.simulate_input(window, "b");
                cx.simulate_keystrokes(window, "enter");
                wait(cx, "cell commit", || settled(cx, 0, step + 1));
            } else {
                VisualTestContext::from_window(window, cx).simulate_event(ScrollEvent {
                    position: point(px(500.0), px(300.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(-1280.0))),
                    ..ScrollEvent::default()
                });
                wait(cx, "grid page", || settled(cx, step * 64, 1));
            }
        }
    });
    // Outside the count, exercise a fresh handle and the full-value prompt.
    if edit {
        use crate::workspace::custom_editor::text_tabs;
        assert!(
            h.focused_text(cx).contains(&"ab,two\n".repeat(10)),
            "{:?}",
            h.focused_text(cx).get(..100)
        );
        cx.simulate_keystrokes(h.window, "down f2");
        wait(cx, "full cell", || {
            h.read_workspace(cx, |ws, cx| {
                ws.extensions
                    .perf_grid()
                    .is_some_and(|grid| grid.read(cx).cell_ready())
            })
        });
        let long = "ü".repeat(1024);
        cx.simulate_keystrokes(h.window, "right");
        cx.simulate_keystrokes(h.window, "shift-enter");
        cx.simulate_input(h.window, "end");
        cx.simulate_keystrokes(h.window, "enter");
        wait(cx, "multiline commit", || settled(cx, 0, 12));
        cx.simulate_keystrokes(h.window, "right");
        h.update_workspace(cx, text_tabs::toggle);
        wait(cx, "text view", || {
            h.read_workspace(cx, |ws, _| ws.extensions.perf_grid().is_none())
        });
        assert!(
            h.focused_text(cx).contains(&format!("\"{long}\nend\"")),
            "{:?}",
            h.focused_text(cx).lines().take(14).collect::<Vec<_>>()
        );
        h.update_workspace(cx, text_tabs::toggle);
        wait(cx, "restored grid", || settled(cx, 0, 1));
        assert_eq!(
            h.read_workspace(cx, |ws, cx| ws
                .extensions
                .perf_grid()
                .map(|grid| grid.read(cx).position())),
            Some((11, 1, 0))
        );
    }
    h.read_workspace(cx, |ws, _| ws.extensions.stop_perf_editors());
    check(name, &counts);
}

/// A panel of a million rows: scrolling fetches pages, picking a row renders the model again.
#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_extension_panel(cx: &mut TestAppContext) {
    use crate::workspace::extensions::views::{model::ViewKey, select_extension_view};
    let _fixture = Fixture::install(&[Extension::Panel]);
    let name = "scrolling_extension_panel";
    let h = Harness::boot(name, OpenFile::Main, cx);
    h.update_workspace(cx, |ws, window, cx| {
        let key = ViewKey {
            extension: "example.data-browser".to_owned(),
            view: "records".to_owned(),
        };
        select_extension_view(ws, key, window, cx);
    });
    let has_row = |cx: &TestAppContext, index| {
        h.read_workspace(cx, |ws, cx| {
            ws.extensions
                .perf_panel()
                .is_some_and(|panel| panel.read(cx).perf_has_row(index))
        })
    };
    wait(cx, "first rows", || has_row(cx, 0));
    let counts = h.measure(cx, |cx, _| {
        for step in 1..=10 {
            let row = step * 50_000;
            h.update_workspace(cx, |ws, _, cx| {
                if let Some(panel) = ws.extensions.perf_panel() {
                    panel.update(cx, |panel, cx| panel.perf_scroll(row, cx));
                }
            });
            wait(cx, "rows page", || has_row(cx, row));
        }
        h.update_workspace(cx, |ws, _, cx| {
            if let Some(panel) = ws.extensions.perf_panel() {
                panel.update(cx, |panel, cx| panel.perf_pick(500_000, cx));
            }
        });
        wait(cx, "detail", || {
            h.read_workspace(cx, |ws, cx| {
                ws.extensions
                    .perf_panel()
                    .and_then(|panel| panel.read(cx).perf_detail_title())
                    .is_some()
            })
        });
    });
    h.update_workspace(cx, |ws, _, _| ws.extensions.stop_perf_views());
    check(name, &counts);
}
