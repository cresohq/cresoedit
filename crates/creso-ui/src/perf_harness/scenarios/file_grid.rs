//! A grid that owns its file: opening it, paging through it, and editing cells.
use super::super::fixture::{GRID_FILE, sandbox_home, write_grid_file};
use super::extension_fixture::{Extension, Fixture, wait};
use super::extension_steps::{position, rows_ready, scroll_page, stop_and_wait};
use super::*;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn opening_a_file_grid(cx: &mut TestAppContext) {
    let _fixture = Fixture::install(&[Extension::EnvEditor]);
    let name = "opening_a_file_grid";
    let h = Harness::boot(name, OpenFile::Main, cx);
    let path = sandbox_home().join("projects").join(name).join(GRID_FILE);
    write_grid_file(&path);
    let counts = h.measure(cx, |cx, _| {
        h.update_workspace(cx, |ws, window, cx| {
            ws.open_file_at_location(path, 1, 1, window, cx);
        });
        wait(cx, "the grid", || rows_ready(&h, cx, 0));
    });
    stop_and_wait(&h, cx, &["example.env-editor"]);
    check(name, &counts);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_a_file_grid(cx: &mut TestAppContext) {
    grid(cx, false);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn editing_a_file_grid(cx: &mut TestAppContext) {
    grid(cx, true);
}

fn grid(cx: &mut TestAppContext, edit: bool) {
    let _fixture = Fixture::install(&[Extension::EnvEditor]);
    let name = if edit {
        "editing_a_file_grid"
    } else {
        "scrolling_a_file_grid"
    };
    let h = Harness::boot(name, OpenFile::FileGrid, cx);
    wait(cx, "the grid", || rows_ready(&h, cx, 0));
    h.focus_editor(cx);
    let counts = h.measure(cx, |cx, window| {
        for _ in 0..10 {
            if edit {
                cx.simulate_keystrokes(window, "down a");
                cx.simulate_input(window, "b");
                let (_, before) = position(&h, cx);
                cx.simulate_keystrokes(window, "enter");
                wait(cx, "the cell commit", || {
                    position(&h, cx).1 > before && rows_ready(&h, cx, 0)
                });
            } else {
                scroll_page(&h, cx);
            }
        }
        if edit {
            // An edit changes one row. Undoing it loads the layout and every visible row again.
            for _ in 0..5 {
                let (_, before) = position(&h, cx);
                cx.simulate_keystrokes(window, "secondary-z");
                wait(cx, "the undo", || {
                    position(&h, cx).1 > before && rows_ready(&h, cx, 0)
                });
            }
        }
    });
    if edit {
        let dirty = h.read_workspace(cx, |ws, _| {
            ws.tabs
                .documents()
                .iter()
                .any(creso_core::Document::is_dirty)
        });
        assert!(dirty, "the edits did not reach the tab");
    } else {
        assert!(position(&h, cx).0 > 0);
    }
    stop_and_wait(&h, cx, &["example.env-editor"]);
    check(name, &counts);
}
