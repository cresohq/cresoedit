//! Outside changes in a window without a project (#312): a clean tab reloads, a dirty tab is
//! marked as changed on disk, and its save is refused instead of overwriting the other
//! program's text. Closing the last file tab stops the poll.
//!
//! These check behavior, not render counts, so they have no baseline entry.
#![expect(
    clippy::panic,
    reason = "test scenario: a broken fixture must fail the scenario"
)]

use std::path::{Path, PathBuf};

use creso_core::DocumentId;
use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::workspace::CresoWorkspace;
use crate::workspace::projectless_probe::hooks;

/// Longer than the poll interval, so one advance runs at least one tick.
const TICK: std::time::Duration = std::time::Duration::from_secs(2);

const CHANGED_ON_DISK: &str =
    "This file changed on disk. Save As to keep your edits in a separate file.";

/// Writes `text` to `path` the way another program would.
#[expect(
    clippy::disallowed_methods,
    reason = "test: plays the other program that writes the file"
)]
fn write_outside(path: &Path, text: &str) {
    let written = std::fs::write(path, text);
    assert!(written.is_ok(), "{}: {written:?}", path.display());
}

#[expect(clippy::disallowed_methods, reason = "test: reads the file back")]
fn read_disk(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn tick(cx: &TestAppContext) {
    cx.executor().advance_clock(TICK);
    cx.run_until_parked();
}

fn focused_tab(harness: &Harness, cx: &TestAppContext) -> Option<(DocumentId, PathBuf)> {
    harness.read_workspace(cx, |workspace, _| {
        let id = workspace.active_focused_doc_id()?;
        Some((id, workspace.tabs.document(id)?.path()?.to_path_buf()))
    })
}

fn read<R>(harness: &Harness, cx: &TestAppContext, read: impl FnOnce(&CresoWorkspace) -> R) -> R {
    harness.read_workspace(cx, |workspace, _| read(workspace))
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn outside_changes_without_a_project(cx: &mut TestAppContext) {
    let harness = Harness::boot(
        "outside_changes_without_a_project",
        OpenFile::MainWithoutProject,
        cx,
    );
    assert!(read(&harness, cx, |ws| ws.explorer.tree.is_none()));
    assert!(read(&harness, cx, hooks::polls_outside_changes));
    let Some((id, path)) = focused_tab(&harness, cx) else {
        panic!("the restored window has no focused file tab");
    };

    // A clean tab follows the file.
    write_outside(&path, "fn main() {}\n// changed by another program\n");
    tick(cx);
    assert_eq!(
        harness.focused_text(cx),
        "fn main() {}\n// changed by another program\n"
    );

    // Another program writes again, and the user types before the poll noticed: the save is
    // refused by the file's stamp instead of overwriting the other program's text.
    write_outside(&path, "appended by another program\n");
    harness.focus_editor(cx);
    cx.simulate_input(harness.window, "x");
    cx.run_until_parked();
    harness.update_workspace(cx, |ws, window, cx| hooks::save_tab(ws, id, window, cx));
    assert_eq!(read_disk(&path), "appended by another program\n");
    assert!(read(&harness, cx, |ws| hooks::marked_changed_on_disk(
        ws, id
    )));
    assert_eq!(
        read(&harness, cx, hooks::status_message),
        Some(CHANGED_ON_DISK.to_owned())
    );

    // The poll keeps the edits and the mark; saving stays refused.
    tick(cx);
    assert!(harness.focused_text(cx).contains('x'));
    assert!(read(&harness, cx, |ws| hooks::marked_changed_on_disk(
        ws, id
    )));
    harness.update_workspace(cx, |ws, window, cx| hooks::save_tab(ws, id, window, cx));
    assert_eq!(read_disk(&path), "appended by another program\n");

    // No file tab left: the poll stops (free when unused).
    harness.update_workspace(cx, |ws, window, cx| {
        hooks::close_tab_discarding(ws, id, window, cx);
    });
    tick(cx);
    assert!(!read(&harness, cx, hooks::polls_outside_changes));
}
