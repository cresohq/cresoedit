//! Exercise the real editor, timer and asynchronous save with the test executor's clock.
#![expect(
    clippy::panic,
    reason = "test scenario: a broken fixture must fail the scenario"
)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::{AutosaveTiming, DocumentId};
use creso_kit::TestAppContext;

use super::{Harness, OpenFile};
use crate::workspace::projectless_probe::hooks;

#[expect(clippy::disallowed_methods, reason = "test: reads the file back")]
fn read_disk(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Writes `text` to `path` the way another program would.
#[expect(
    clippy::disallowed_methods,
    reason = "test: plays the other program that writes the file"
)]
fn write_outside(path: &Path, text: &str) {
    let written = std::fs::write(path, text);
    assert!(written.is_ok(), "{}: {written:?}", path.display());
}

fn focused_tab(harness: &Harness, cx: &TestAppContext) -> (DocumentId, PathBuf) {
    harness
        .read_workspace(cx, |ws, _| {
            let id = ws.active_focused_doc_id()?;
            Some((id, ws.tabs.document(id)?.path()?.to_path_buf()))
        })
        .unwrap_or_else(|| panic!("the window has no focused file tab"))
}

fn shows_unsaved_dot(harness: &Harness, id: DocumentId, cx: &TestAppContext) -> bool {
    harness.read_workspace(cx, |ws, _| {
        ws.tabs
            .document(id)
            .is_some_and(|doc| ws.show_dirty_indicator(doc))
    })
}

fn type_text(harness: &Harness, cx: &mut TestAppContext, text: &str) {
    harness.focus_editor(cx);
    cx.simulate_input(harness.window, text);
    cx.run_until_parked();
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn delayed_autosave_waits_for_the_last_edit(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "delayed_autosave",
        OpenFile::Main,
        |config| {
            config.autosave = true;
            config.autosave_timing = AutosaveTiming::AfterDelay;
        },
        cx,
    );
    let dirty = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, _| {
            ws.active_focused_doc_id()
                .and_then(|id| ws.tabs.document(id))
                .map(|doc| (doc.is_dirty(), ws.show_dirty_indicator(doc)))
        })
    };
    let pause = |cx: &TestAppContext| {
        cx.executor().advance_clock(Duration::from_millis(650));
        cx.run_until_parked();
    };
    cx.simulate_input(harness.window, "a");
    cx.run_until_parked();
    pause(cx);
    cx.simulate_input(harness.window, "b");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(dirty(cx), Some((true, true)));
    pause(cx);
    assert_eq!(dirty(cx), Some((false, false)));
    cx.simulate_input(harness.window, "c");
    cx.run_until_parked();
    harness.update_workspace(cx, |ws, window, cx| ws.toggle_autosave(window, cx));
    pause(cx);
    pause(cx);
    assert_eq!(dirty(cx), Some((true, true)));
}

/// Turning autosave on hides the unsaved dots, so the edits made before must be saved too.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn turning_autosave_on_saves_earlier_edits(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "turning_autosave_on",
        OpenFile::Main,
        |config| config.autosave = false,
        cx,
    );
    let (id, path) = focused_tab(&harness, cx);
    type_text(&harness, cx, "typed ");
    assert!(shows_unsaved_dot(&harness, id, cx));
    assert!(!read_disk(&path).contains("typed "));

    harness.update_workspace(cx, |ws, window, cx| ws.toggle_autosave(window, cx));
    assert!(!shows_unsaved_dot(&harness, id, cx));
    assert!(read_disk(&path).contains("typed "));
}

/// Autosave cannot save a tab whose file another program changed: the tab must look unsaved and
/// ask before it closes, instead of staying open without a word.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_tab_autosave_cannot_save_looks_unsaved_and_can_be_closed(cx: &mut TestAppContext) {
    let harness = Harness::boot("autosave_blocked", OpenFile::MainAndLong, cx);
    let (id, path) = focused_tab(&harness, cx);
    write_outside(&path, "written by another program\n");
    type_text(&harness, cx, "mine ");
    assert_eq!(read_disk(&path), "written by another program\n");
    assert!(harness.read_workspace(cx, |ws, _| hooks::marked_changed_on_disk(ws, id)));
    assert!(shows_unsaved_dot(&harness, id, cx));

    harness.update_workspace(cx, |ws, window, cx| {
        let pane = ws.layout.focused_pane();
        ws.request_close_tab_in_pane(pane, id, window, cx);
    });
    assert_eq!(
        harness.read_workspace(cx, |ws, _| hooks::close_prompt(ws)),
        Some(id)
    );
}

/// A reload that read the file before a save must not put the older text back into the tab.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_slow_reload_never_replaces_text_saved_meanwhile(cx: &mut TestAppContext) {
    let harness = Harness::boot("slow_reload", OpenFile::Main, cx);
    let (_, path) = focused_tab(&harness, cx);
    type_text(&harness, cx, "first ");
    write_outside(&path, &read_disk(&path).replace("first", "FIRST"));
    let mut older = Vec::new();
    harness.update_workspace(cx, |ws, window, cx| {
        let current = hooks::read_open_files(ws);
        hooks::show_disk_versions(ws, current, window, cx);
        older = hooks::read_open_files(ws);
    });
    assert!(harness.focused_text(cx).contains("FIRST "));

    type_text(&harness, cx, "second ");
    assert!(read_disk(&path).contains("second "));
    harness.update_workspace(cx, |ws, window, cx| {
        hooks::show_disk_versions(ws, older, window, cx);
    });
    assert!(harness.focused_text(cx).contains("second "));
}

/// Two reloads of one file overlap: the tab ends up with the newer text.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn overlapping_reloads_show_the_newest_text(cx: &TestAppContext) {
    let harness = Harness::boot("overlapping_reloads", OpenFile::Main, cx);
    let (_, path) = focused_tab(&harness, cx);
    let (mut first, mut second) = (Vec::new(), Vec::new());
    write_outside(&path, "first\n");
    harness.update_workspace(cx, |ws, _, _| first = hooks::read_open_files(ws));
    write_outside(&path, "second version\n");
    harness.update_workspace(cx, |ws, _, _| second = hooks::read_open_files(ws));
    harness.update_workspace(cx, |ws, window, cx| {
        hooks::show_disk_versions(ws, first, window, cx);
        hooks::show_disk_versions(ws, second, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(harness.focused_text(cx), "second version\n");
}

/// A program rewrites the file with the same text just before the user types: the first save is
/// refused, and autosave goes on once the reload finds the known text.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn autosave_goes_on_after_a_rewrite_with_the_same_text(cx: &mut TestAppContext) {
    let harness = Harness::boot("same_text_rewrite", OpenFile::Main, cx);
    let (id, path) = focused_tab(&harness, cx);
    write_outside(&path, &read_disk(&path));
    type_text(&harness, cx, "mine ");
    assert!(harness.read_workspace(cx, |ws, _| hooks::marked_changed_on_disk(ws, id)));
    assert!(!read_disk(&path).contains("mine "));

    harness.update_workspace(cx, |ws, window, cx| {
        let current = hooks::read_open_files(ws);
        hooks::show_disk_versions(ws, current, window, cx);
    });
    cx.run_until_parked();
    assert!(!harness.read_workspace(cx, |ws, _| hooks::marked_changed_on_disk(ws, id)));
    assert!(read_disk(&path).contains("mine "));
    assert!(!shows_unsaved_dot(&harness, id, cx));
}
