//! TODO Explorer (#301): `!` in Quick Open scans the project in the background, lists its
//! markers, narrows them by marker and text, and Enter opens the marker's line, also after an
//! edit moved it.
//!
//! These check the list and the caret; they do not count renders, so they have no baseline entry.

use std::path::{Path, PathBuf};

use creso_kit::TestAppContext;
use creso_kit::component::input::Position;

use super::super::fixture::{Harness, OpenFile};
use crate::modals::QuickOpenItem;

const TASKS_RS: &str = "fn main() {
    let note = \"TODO: not a marker, a string\";
    // TODO: check the session
}

// FIXME(ana): handle offline
";

const NOTES_MD: &str = "# Notes

- TODO: write the docs
";

fn project_root(harness: &Harness, cx: &TestAppContext) -> PathBuf {
    harness
        .read_workspace(cx, |workspace, _| {
            workspace.explorer.root_path().map(Path::to_path_buf)
        })
        .unwrap_or_default()
}

#[expect(clippy::disallowed_methods, reason = "test setup in the sandbox HOME")]
fn write_marker_files(root: &Path) {
    let written = std::fs::write(root.join("src/tasks.rs"), TASKS_RS)
        .and_then(|()| std::fs::write(root.join("notes.md"), NOTES_MD));
    assert!(written.is_ok(), "could not write the marker files");
}

/// `(path, line, marker)` of the marker rows Quick Open shows for `query`.
fn marker_rows(
    harness: &Harness,
    cx: &TestAppContext,
    query: &str,
) -> Vec<(String, usize, String)> {
    harness.read_workspace(cx, |workspace, cx| {
        workspace
            .quick_open_items(query, cx)
            .into_iter()
            .filter_map(|item| match item {
                QuickOpenItem::Marker(hit) => {
                    Some((hit.relative_path, hit.line_number, hit.marker.to_string()))
                }
                _ => None,
            })
            .collect()
    })
}

fn row(path: &str, line: usize, marker: &str) -> (String, usize, String) {
    (path.to_owned(), line, marker.to_owned())
}

/// File name and 1-based caret line in the focused pane.
fn caret(harness: &Harness, cx: &TestAppContext) -> (String, u32) {
    let read = harness.read_workspace(cx, |workspace, cx| {
        let id = workspace.active_focused_doc_id()?;
        let name = workspace.tabs.document(id)?.path()?.file_name()?;
        let line = workspace
            .editors
            .get(&id)?
            .state
            .read(cx)
            .cursor_position()
            .line;
        Some((name.to_string_lossy().into_owned(), line + 1))
    });
    read.unwrap_or_default()
}

fn type_query(harness: &Harness, cx: &TestAppContext, query: &str) {
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_quick_open_with_prefix(query, window, cx);
    });
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn todo_explorer_lists_markers_and_opens_their_lines(cx: &mut TestAppContext) {
    let harness = Harness::boot("todo_explorer", OpenFile::Main, cx);
    write_marker_files(&project_root(&harness, cx));
    assert!(
        marker_rows(&harness, cx, "!").is_empty(),
        "markers were listed before anyone asked"
    );

    type_query(&harness, cx, "!");
    assert_eq!(
        marker_rows(&harness, cx, "!"),
        vec![
            row("notes.md", 3, "TODO"),
            row("src/tasks.rs", 3, "TODO"),
            row("src/tasks.rs", 6, "FIXME"),
        ]
    );
    let done_note = harness.read_workspace(cx, |workspace, _| {
        crate::todo_explorer::list_note(workspace, "", 3)
    });
    assert_eq!(
        done_note, None,
        "a finished scan still says it is searching"
    );
    assert_eq!(
        marker_rows(&harness, cx, "!fixme"),
        vec![row("src/tasks.rs", 6, "FIXME")]
    );
    assert_eq!(
        marker_rows(&harness, cx, "!todo session"),
        vec![row("src/tasks.rs", 3, "TODO")]
    );
    let empty_note = harness.read_workspace(cx, |workspace, _| {
        crate::todo_explorer::list_note(workspace, "hack", 0)
    });
    assert_eq!(empty_note.as_deref(), Some("No markers match this filter."));

    type_query(&harness, cx, "!todo session");
    cx.simulate_keystrokes(harness.window, "enter");
    cx.run_until_parked();
    assert_eq!(caret(&harness, cx), (String::from("tasks.rs"), 3));
    let closed = harness.read_workspace(cx, |workspace, _| {
        workspace.modal.active.is_none() && workspace.modal.todo_explorer.is_idle()
    });
    assert!(closed, "Quick Open or its scan outlived the jump");

    // Two lines typed above the marker: the old result still lands on the marker.
    type_query(&harness, cx, "!fixme");
    let stale = harness.read_workspace(cx, |workspace, _| {
        crate::todo_explorer::quick_open_hits(workspace, "fixme")
    });
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.dismiss_modal(window, cx);
    });
    harness.update_focused_editor(cx, |state, window, cx| {
        state.set_cursor_position(Position::new(0, 0), window, cx);
    });
    cx.simulate_input(harness.window, "use a;\nuse b;\n");
    cx.run_until_parked();
    let hit = stale.into_iter().next();
    assert!(hit.is_some(), "no FIXME marker listed");
    harness.update_workspace(cx, |workspace, window, cx| {
        if let Some(hit) = hit {
            crate::todo_explorer::open_marker(workspace, hit, window, cx);
        }
    });
    assert_eq!(caret(&harness, cx), (String::from("tasks.rs"), 8));
}
