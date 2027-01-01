//! Switching the project of a window: what was open stays with its project and comes back.
//!
//! These check state, not render counts.
#![expect(
    clippy::panic,
    reason = "test scenario: a broken fixture must fail the scenario"
)]

use std::path::{Path, PathBuf};

use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::workspace::watch_hooks::{HeldWatchers, is_watched};

/// A second project beside the one of `harness`, with one file.
#[expect(clippy::disallowed_methods, reason = "test: writes a fixture")]
pub(super) fn other_project(
    harness: &Harness,
    name: &str,
    cx: &TestAppContext,
) -> (PathBuf, PathBuf) {
    let Some(first) = harness.read_workspace(cx, |ws, _| ws.launch_project_root()) else {
        panic!("the fixture project did not open");
    };
    let second = first.with_file_name(name);
    let written = std::fs::create_dir_all(second.join("docs"))
        .and_then(|()| std::fs::write(second.join("notes.md"), "# Other\n"));
    assert!(written.is_ok(), "{written:?}");
    (first, second)
}

fn open(harness: &Harness, root: &Path, cx: &TestAppContext) {
    harness.update_workspace(cx, |ws, window, cx| ws.open_project_async(root, window, cx));
    cx.run_until_parked();
}

/// The texts of all tabs.
fn texts(harness: &Harness, cx: &TestAppContext) -> Vec<String> {
    harness.read_workspace(cx, |ws, _| {
        let documents = ws.tabs.documents().iter();
        documents.map(creso_core::Document::text).collect()
    })
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
#[expect(clippy::disallowed_methods, reason = "test: reads the file back")]
fn unsaved_text_stays_with_its_project(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "switch_unsaved",
        OpenFile::Main,
        |config| config.autosave = false,
        cx,
    );
    let (first, second) = other_project(&harness, "switch_unsaved_other", cx);
    harness.update_workspace(cx, |ws, _, _| {
        ws.explorer.expanded_dirs.insert(first.join("src"));
    });
    harness.focus_editor(cx);
    cx.simulate_input(harness.window, "unsaved_word ");
    cx.run_until_parked();

    open(&harness, &second, cx);
    assert!(
        !harness.has_dialog(cx),
        "text that is backed up needs no question"
    );
    assert_eq!(texts(&harness, cx), Vec::<String>::new());
    harness.read_workspace(cx, |ws, _| {
        assert_eq!(ws.explorer.root_path(), Some(&*second));
        assert!(ws.explorer.expanded_dirs.is_empty());
    });
    let on_disk = std::fs::read_to_string(first.join("src/main.rs")).unwrap_or_default();
    assert!(!on_disk.contains("unsaved_word"), "nobody saved it");

    open(&harness, &first, cx);
    let back = texts(&harness, cx);
    assert!(
        matches!(back.as_slice(), [text] if text.contains("unsaved_word ")),
        "{back:?}"
    );
    harness.read_workspace(cx, |ws, _| {
        assert!(
            ws.tabs
                .documents()
                .iter()
                .all(creso_core::Document::is_dirty)
        );
        assert!(ws.explorer.expanded_dirs.contains(&first.join("src")));
    });
}

/// Clicks that are faster than a project opens: the last one counts, and nothing of the others
/// arrives later.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_last_of_several_quick_switches_counts(cx: &TestAppContext) {
    let harness = Harness::boot("switch_quickly", OpenFile::Main, cx);
    let (first, second) = other_project(&harness, "switch_quickly_other", cx);
    let opened = harness.read_workspace(cx, |ws, _| ws.open_file_paths());
    for (last, before) in [(&second, &first), (&first, &second)] {
        harness.update_workspace(cx, |ws, window, cx| {
            for root in [last, before, last] {
                ws.open_project_async(root, window, cx);
            }
        });
        cx.run_until_parked();
        harness.read_workspace(cx, |ws, cx| {
            assert_eq!(ws.explorer.root_path(), Some(&**last));
            assert_eq!(ws.chat().bound_agent_cwd(cx), **last);
            // The second project has no repository.
            assert_eq!(ws.git.repo.is_some(), *last == first);
            let expected = if *last == first { &*opened } else { &[] };
            assert_eq!(ws.open_file_paths(), expected);
        });
    }
}

/// Registering the folders of a large project takes seconds on Linux. The window shows the project
/// before that, and then catches up with what changed in the meantime.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
#[expect(clippy::disallowed_methods, reason = "test: writes a file")]
fn a_project_opens_before_its_watcher_runs(cx: &TestAppContext) {
    let harness = Harness::boot("switch_late_watcher", OpenFile::Main, cx);
    let (first, second) = other_project(&harness, "switch_late_watcher_other", cx);
    let new_file = second.join("written-meanwhile.md");
    let removed = std::fs::remove_file(&new_file);
    assert!(removed.is_ok() || !new_file.exists());
    let (release, held) = async_channel::bounded(1);
    cx.update(|cx| cx.set_global(HeldWatchers(held)));
    let wait = |milliseconds, cx: &TestAppContext| {
        let time = std::time::Duration::from_millis(milliseconds);
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    };
    let shows = |root: &Path, watched: bool, cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, cx| {
            assert_eq!(ws.explorer.root_path(), Some(root));
            assert_eq!(ws.chat().bound_agent_cwd(cx), root);
            assert_eq!(is_watched(ws), watched);
        });
    };
    let lists_new_file = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, _| {
            let tree = ws.explorer.tree.as_ref();
            let in_tree = tree.is_some_and(|tree| {
                let rows = tree.visible_rows(&ws.explorer.expanded_dirs);
                rows.rows.iter().any(|row| row.path == new_file)
            });
            let files = &ws.explorer.quick_open_files;
            let in_quick_open = files.iter().any(|file| file.full_path == new_file);
            (in_tree, in_quick_open)
        })
    };

    open(&harness, &second, cx);
    wait(100, cx);
    shows(&second, false, cx);
    let written = std::fs::write(&new_file, "# New\n");
    assert!(written.is_ok(), "{written:?}");
    // The user is faster than the watcher, which is dropped with its project.
    open(&harness, &first, cx);
    wait(100, cx);
    shows(&first, false, cx);
    let removed = std::fs::remove_file(&new_file);
    assert!(removed.is_ok(), "{removed:?}");
    open(&harness, &second, cx);
    wait(100, cx);
    shows(&second, false, cx);
    assert_eq!(lists_new_file(cx), (false, false));
    let written = std::fs::write(&new_file, "# New\n");
    assert!(written.is_ok(), "{written:?}");

    drop(release);
    cx.run_until_parked();
    shows(&second, true, cx);
    wait(1_000, cx);
    assert_eq!(lists_new_file(cx), (true, true));
}
