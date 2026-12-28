//! An XLSX sheet in Creso Tables: opening it, paging through it, and editing cells.
use super::super::fixture::{WORKBOOK_FILE, WORKBOOK_ROWS, sandbox_home};
use super::super::workbook_fixture::write_workbook;
use super::extension_fixture::{Extension, Fixture, wait};
use super::extension_steps::{position, rows_ready, scroll_page, stop_and_wait};
use super::*;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn opening_an_xlsx_sheet(cx: &mut TestAppContext) {
    let _fixture = Fixture::install(&[Extension::Tables]);
    let name = "opening_an_xlsx_sheet";
    let h = Harness::boot(name, OpenFile::Main, cx);
    let path = sandbox_home()
        .join("projects")
        .join(name)
        .join(WORKBOOK_FILE);
    write_workbook(&path, WORKBOOK_ROWS);
    let counts = h.measure(cx, |cx, _| {
        h.update_workspace(cx, |ws, window, cx| {
            ws.open_file_at_location(path, 1, 1, window, cx);
        });
        wait(cx, "the sheet", || rows_ready(&h, cx, 0));
    });
    stop_and_wait(&h, cx, &["creso.tables"]);
    check(name, &counts);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_an_xlsx_sheet(cx: &mut TestAppContext) {
    sheet(cx, false);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn editing_an_xlsx_sheet(cx: &mut TestAppContext) {
    sheet(cx, true);
}

fn sheet(cx: &mut TestAppContext, edit: bool) {
    let _fixture = Fixture::install(&[Extension::Tables]);
    let name = if edit {
        "editing_an_xlsx_sheet"
    } else {
        "scrolling_an_xlsx_sheet"
    };
    let h = Harness::boot(name, OpenFile::Workbook, cx);
    wait(cx, "the sheet", || rows_ready(&h, cx, 0));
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
    stop_and_wait(&h, cx, &["creso.tables"]);
    check(name, &counts);
}
