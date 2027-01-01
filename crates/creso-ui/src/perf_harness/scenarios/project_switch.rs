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
