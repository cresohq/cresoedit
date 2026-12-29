//! The Quick Open list follows the files on disk, but a save that replaces a file does not scan
//! the project again. Checks state, not render counts.
#![expect(
    clippy::disallowed_methods,
    reason = "test scenario: plays the other program that writes the files"
)]

use std::path::PathBuf;
use std::sync::Arc;

use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile, sandbox_home};
use crate::workspace::quick_open_index;

fn listed(harness: &Harness, cx: &TestAppContext, name: &str) -> bool {
    harness.read_workspace(cx, |ws, _| {
        let mut files = ws.explorer.quick_open_files.iter();
        files.any(|file| file.relative_path == name)
    })
}

/// Reports `name` as changed. Returns whether that scanned the project, which drops the marker
/// entry added before.
fn scans_after_change(harness: &Harness, cx: &TestAppContext, name: &str) -> bool {
    harness.update_workspace(cx, |ws, _, cx| {
        let files = Arc::make_mut(&mut ws.explorer.quick_open_files);
        files.retain(|file| file.relative_path != "marker");
        if let Some(mut marker) = files.first().cloned() {
            "marker".clone_into(&mut marker.relative_path);
            files.push(marker);
        }
        quick_open_index::apply_files(ws, [PathBuf::from(name)].into(), cx);
    });
    !listed(harness, cx, "marker")
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn quick_open_scans_only_for_new_and_removed_files(cx: &TestAppContext) {
    let harness = Harness::boot("quick_open_list", OpenFile::Main, cx);
    let project = sandbox_home().join("projects/quick_open_list");
    let write = |name: &str| {
        let written = std::fs::write(project.join(name), "text\n");
        assert!(written.is_ok(), "{name}: {written:?}");
    };
    let remove = |name: &str| {
        let removed = std::fs::remove_file(project.join(name));
        assert!(removed.is_ok(), "{name}: {removed:?}");
    };
    assert!(listed(&harness, cx, "README.md"));

    write("README.md");
    assert!(!scans_after_change(&harness, cx, "README.md"));

    write("new.txt");
    assert!(scans_after_change(&harness, cx, "new.txt"));
    assert!(listed(&harness, cx, "new.txt"));

    // An ignored file is looked at once, not on every write.
    write(".ignore");
    write("app.log");
    assert!(std::fs::write(project.join(".ignore"), "*.log\n").is_ok());
    assert!(scans_after_change(&harness, cx, "app.log"));
    assert!(!listed(&harness, cx, "app.log"));
    assert!(!scans_after_change(&harness, cx, "app.log"));

    remove("new.txt");
    assert!(scans_after_change(&harness, cx, "new.txt"));
    assert!(!listed(&harness, cx, "new.txt"));

    // Removed and created again under the same name.
    remove("app.log");
    assert!(scans_after_change(&harness, cx, "app.log"));
    write("app.log");
    assert!(scans_after_change(&harness, cx, "app.log"));
}
