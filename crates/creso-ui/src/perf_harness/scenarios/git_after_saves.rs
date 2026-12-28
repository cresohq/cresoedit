//! The Git status shows every saved file, also when many saves in a row share one refresh.
//! Checks state, not render counts.
#![expect(
    clippy::disallowed_methods,
    reason = "test scenario: writes the files like a save"
)]

use std::time::Duration;

use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile, sandbox_home};
use crate::workspace::git_ops::refresh_after_file_change;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn saves_in_a_row_all_reach_the_git_status(cx: &TestAppContext) {
    let harness = Harness::boot("git_after_saves", OpenFile::Main, cx);
    let project = sandbox_home().join("projects/git_after_saves");
    let untracked = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, _| {
            let summary = ws.git.summary.as_ref();
            summary.map_or(0, |summary| summary.untracked.len())
        })
    };
    assert_eq!(untracked(cx), 0);
    for saved in 1..=4 {
        let path = project.join(format!("{saved}.txt"));
        let written = std::fs::write(&path, "text\n");
        assert!(written.is_ok(), "{written:?}");
        harness.update_workspace(cx, |ws, window, cx| {
            ws.git.file_changes.add(&path);
            refresh_after_file_change(ws, window, cx);
        });
        if saved == 1 {
            assert_eq!(untracked(cx), 1, "the first save refreshes at once");
        }
    }
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(untracked(cx), 4);
}
