//! A binary file in an extension tab: paging through it and overwriting bytes.
use super::extension_fixture::{Extension, Fixture, wait};
use super::extension_steps::{position, rows_ready, scroll_page, stop_and_wait, type_and_wait};
use super::*;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_a_byte_editor(cx: &mut TestAppContext) {
    bytes(cx, false);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn editing_a_byte_editor(cx: &mut TestAppContext) {
    bytes(cx, true);
}

fn bytes(cx: &mut TestAppContext, edit: bool) {
    let _fixture = Fixture::install(&[Extension::ByteEditor]);
    let name = if edit {
        "editing_a_byte_editor"
    } else {
        "scrolling_a_byte_editor"
    };
    let h = Harness::boot(name, OpenFile::Binary, cx);
    wait(cx, "the byte editor", || rows_ready(&h, cx, 0));
    h.focus_editor(cx);
    let counts = h.measure(cx, |cx, _| {
        for _ in 0..10 {
            if edit {
                // Two hex digits overwrite one byte.
                type_and_wait(&h, cx, "a");
                type_and_wait(&h, cx, "b");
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
    stop_and_wait(&h, cx, &["example.byte-editor"]);
    check(name, &counts);
}
