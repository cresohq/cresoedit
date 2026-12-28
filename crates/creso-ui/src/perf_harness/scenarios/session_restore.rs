//! Restoring panes, carets, and scroll positions when a window reopens (#137).
//!
//! These check where the tabs and carets land; they do not count renders, so they have no
//! baseline entry.
#![expect(
    clippy::panic,
    reason = "test scenario: a broken fixture must fail the scenario"
)]

use std::path::{Path, PathBuf};

use creso_core::{EditorSession, FileView, LayoutNode, SavedAxis, SplitNode};
use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::actions::{CloseTab, ReopenClosedTab, ToggleSplitEditor};
use crate::workspace::editor_state;

/// The saved state of a window: `main.rs` left, `long.rs` right and focused, with a selection
/// in `long.rs` and a caret in `main.rs` past the end of the file.
fn saved_split(project: &Path) -> EditorSession {
    let main = project.join("src/main.rs");
    let long = project.join("src/long.rs");
    EditorSession {
        layout: vec![
            LayoutNode::split(SavedAxis::Vertical, 0.3),
            LayoutNode::pane(vec![main.clone()], Some(main.clone())),
            LayoutNode::pane(vec![long.clone()], Some(long.clone())),
        ],
        focused_pane: 1,
        files: vec![
            FileView {
                path: long,
                line: 800,
                column: 2,
                anchor_line: Some(790),
                anchor_column: Some(0),
                scroll_top: 12_000,
            },
            FileView {
                path: main,
                line: 99_999,
                ..FileView::default()
            },
        ],
    }
}

/// The saved position of the open file named `name`.
fn view_of(harness: &Harness, name: &str, cx: &TestAppContext) -> Option<FileView> {
    harness.read_workspace(cx, |workspace, cx| {
        let id = workspace
            .tabs
            .documents()
            .iter()
            .find(|doc| doc.path().is_some_and(|path| path.ends_with(name)))?
            .id();
        editor_state::file_view(workspace, id, cx)
    })
}

fn focused_name(harness: &Harness, cx: &TestAppContext) -> Option<PathBuf> {
    harness.read_workspace(cx, |workspace, _| {
        let id = workspace.active_focused_doc_id()?;
        workspace
            .tabs
            .document(id)?
            .path()?
            .file_name()
            .map(PathBuf::from)
    })
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn restores_split_layout_and_file_positions(cx: &TestAppContext) {
    let harness = Harness::boot_restoring(
        "restore_split_layout",
        OpenFile::MainAndLong,
        saved_split,
        cx,
    );
    let (panes, ratio) = harness.read_workspace(cx, |workspace, _| {
        let ratio = match workspace.layout.root() {
            SplitNode::Split { ratio, .. } => Some(*ratio),
            SplitNode::Leaf(_) => None,
        };
        (workspace.layout.pane_count(), ratio)
    });
    assert_eq!(panes, 2);
    assert!(
        ratio.is_some_and(|ratio| (ratio - 0.3).abs() < 1e-6),
        "ratio {ratio:?}"
    );
    assert_eq!(focused_name(&harness, cx), Some(PathBuf::from("long.rs")));

    let long = view_of(&harness, "long.rs", cx).unwrap_or_default();
    assert_eq!((long.line, long.column), (800, 2));
    assert_eq!(long.anchor(), (790, 0));
    assert!(long.scroll_top > 0, "long.rs is not scrolled");

    // main.rs is shorter than the saved caret line: the caret lands at the end of the file.
    let main = view_of(&harness, "main.rs", cx).unwrap_or_default();
    let last_line = harness.read_workspace(cx, |workspace, _| {
        let doc = workspace
            .tabs
            .documents()
            .iter()
            .find(|doc| doc.path().is_some_and(|path| path.ends_with("main.rs")))?;
        // The line after the final newline is the last one.
        u32::try_from(doc.text().matches('\n').count()).ok()
    });
    assert_eq!(Some(main.line), last_line, "{main:?}");

    // The next save keeps the layout as it was restored.
    let saved = harness.read_window(cx, |workspace, window, cx| {
        workspace.snapshot_window_session(window, cx).editor
    });
    let expected = saved_split(Path::new("/unused"));
    assert_eq!(saved.layout.len(), expected.layout.len());
    assert_eq!(saved.focused_pane, 1);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_reopened_tab_keeps_its_caret(cx: &mut TestAppContext) {
    let harness = Harness::boot("reopen_tab_caret", OpenFile::MainAndLong, cx);
    let long = harness.read_workspace(cx, |workspace, _| {
        workspace
            .tabs
            .documents()
            .iter()
            .filter_map(|doc| doc.path())
            .find(|path| path.ends_with("long.rs"))
            .map(PathBuf::from)
    });
    let long = long.unwrap_or_default();
    harness.update_workspace(cx, move |workspace, window, cx| {
        workspace.open_file_at_location(long, 500, 3, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(focused_name(&harness, cx), Some(PathBuf::from("long.rs")));

    cx.dispatch_action(harness.window, CloseTab);
    cx.run_until_parked();
    assert!(
        view_of(&harness, "long.rs", cx).is_none(),
        "long.rs is still open"
    );

    cx.dispatch_action(harness.window, ReopenClosedTab);
    cx.run_until_parked();
    assert_eq!(focused_name(&harness, cx), Some(PathBuf::from("long.rs")));
    let view = view_of(&harness, "long.rs", cx).unwrap_or_default();
    assert_eq!((view.line, view.column), (499, 2));
    assert!(view.scroll_top > 0, "long.rs is not scrolled");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn switching_projects_and_back_restores_the_layout(cx: &mut TestAppContext) {
    let harness = Harness::boot("switch_back_layout", OpenFile::MainAndLong, cx);
    let (root, long) = harness.read_workspace(cx, |workspace, _| {
        let long = workspace
            .tabs
            .documents()
            .iter()
            .filter_map(|doc| doc.path())
            .find(|path| path.ends_with("long.rs"))
            .map(PathBuf::from);
        (workspace.launch_project_root(), long)
    });
    let (Some(root), Some(long)) = (root, long) else {
        panic!("the fixture project did not open");
    };
    harness.update_workspace(cx, move |workspace, window, cx| {
        workspace.open_file_at_location(long, 700, 5, window, cx);
    });
    cx.run_until_parked();
    cx.dispatch_action(harness.window, ToggleSplitEditor);
    cx.run_until_parked();
    let panes = |cx: &TestAppContext| harness.read_workspace(cx, |ws, _| ws.layout.pane_count());
    assert_eq!(panes(cx), 2);

    let other = root.with_file_name("switch_back_other");
    std::fs::create_dir_all(&other).unwrap_or_else(|err| panic!("{err}"));
    std::fs::write(other.join("notes.md"), "# Other\n").unwrap_or_else(|err| panic!("{err}"));
    harness.update_workspace(cx, move |workspace, window, cx| {
        workspace.open_project_async(&other, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(panes(cx), 1);
    assert!(
        view_of(&harness, "long.rs", cx).is_none(),
        "long.rs stayed open"
    );

    harness.update_workspace(cx, move |workspace, window, cx| {
        workspace.open_project_async(&root, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(panes(cx), 2);
    let view = view_of(&harness, "long.rs", cx).unwrap_or_default();
    assert_eq!((view.line, view.column), (699, 4));
}
