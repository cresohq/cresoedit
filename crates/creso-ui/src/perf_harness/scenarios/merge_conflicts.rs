//! Merge conflicts in the editor: typing and scrolling with the buttons on screen must render no
//! more than without them, and a file is staged only once its last conflict is resolved and
//! saved.
#![expect(
    clippy::panic,
    clippy::disallowed_methods,
    reason = "test scenario: makes a merge conflict and reads the index back"
)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use gpui_kit::TestAppContext;
use gpui_kit::component::input::{Position, Undo};

use super::super::Counts;
use super::super::fixture::{Harness, OpenFile, check_no_more_than, sandbox_home};
use super::{STEPS, scroll_editor, type_characters};
use crate::actions::{
    AcceptBothConflictSides, AcceptCurrentConflictSide, AcceptIncomingConflictSide, NextConflict,
    SaveFile,
};
use crate::workspace::merge_conflicts::open_conflict;

const FILE: &str = "src/conflict.rs";
/// Longer than the pause before a changed text is scanned again.
const SETTLE: Duration = Duration::from_secs(1);

/// A window that shows `src/conflict.rs` in the middle of a merge with two conflicts.
struct Conflicted {
    harness: Harness,
    project: PathBuf,
}

fn git(project: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args([
            "-c",
            "user.name=Perf",
            "-c",
            "user.email=perf@example.invalid",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "merge.conflictStyle=merge",
        ])
        .args(args)
        .current_dir(project)
        .output()
        .unwrap_or_else(|err| panic!("git {args:?}: {err}"))
}

/// A long file whose second line and last line say `side`.
fn source(side: &str) -> String {
    let lines = "fn line() {}\n".repeat(1_000);
    format!("// top\nconst A: &str = \"{side}\";\n{lines}const B: &str = \"{side}\";\n")
}

fn settle(cx: &TestAppContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(SETTLE);
    cx.run_until_parked();
}

impl Conflicted {
    /// A window with autosave off, so that the scenario decides when the file is saved.
    fn boot(scenario: &str, cx: &TestAppContext) -> Self {
        Self::boot_with_autosave(scenario, false, cx)
    }

    /// `autosave` on keeps the default settings of `typing_single_pane`, whose counts the typing
    /// scenario must not exceed: with autosave off, the window title gains the unsaved marker on
    /// the first key, which the Linux and Windows title bar draws once more.
    fn boot_with_autosave(scenario: &str, autosave: bool, cx: &TestAppContext) -> Self {
        let harness = Harness::boot_with(
            scenario,
            OpenFile::Main,
            |config| {
                config.autosave = autosave;
                config.preview_tabs = false;
            },
            cx,
        );
        let project = sandbox_home().join("projects").join(scenario);
        let commit = |side: &str| {
            let written = std::fs::write(project.join(FILE), source(side));
            assert!(written.is_ok(), "{written:?}");
            git(&project, &["add", "."]);
            git(&project, &["commit", "--quiet", "--message", side]);
        };
        commit("base");
        git(&project, &["switch", "--quiet", "--create", "feature"]);
        commit("theirs");
        git(&project, &["switch", "--quiet", "main"]);
        commit("ours");
        assert!(!git(&project, &["merge", "feature"]).status.success());
        harness.update_workspace(cx, |ws, window, cx| ws.refresh_git_async(window, cx));
        let this = Self { harness, project };
        this.harness.update_workspace(cx, |ws, window, cx| {
            let Some(root) = ws.root_git_repo_root() else {
                panic!("no repository");
            };
            open_conflict(ws, &root, FILE, window, cx);
        });
        settle(cx);
        assert_eq!(this.bars(cx), 2);
        this
    }

    /// How many conflicts have buttons.
    fn bars(&self, cx: &TestAppContext) -> usize {
        self.harness.read_workspace(cx, |ws, _| {
            ws.active_focused_doc_id()
                .and_then(|id| ws.editors.get(&id))
                .map_or(0, crate::workspace::merge_conflicts::shown_for_perf)
        })
    }

    fn save(&self, cx: &mut TestAppContext) {
        cx.dispatch_action(self.harness.window, SaveFile);
        settle(cx);
    }

    /// Whether Git still lists the file as conflicted.
    fn unmerged(&self) -> bool {
        !git(&self.project, &["ls-files", "--unmerged"])
            .stdout
            .is_empty()
    }

    fn staged(&self) -> String {
        let output = git(&self.project, &["show", &format!(":{FILE}")]);
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn row(&self, cx: &TestAppContext) -> u32 {
        let mut row = 0;
        self.harness.update_focused_editor(cx, |state, _, _| {
            row = state.cursor_position().line;
        });
        row
    }
}

/// `counts` without the bars, which must be redrawn at most once each, not per step.
fn without_bars(mut counts: Counts) -> Counts {
    let bars = counts.remove("ConflictBar").unwrap_or(0);
    assert!(bars <= 2, "the conflict bars rendered {bars} times");
    counts
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_in_a_conflicted_file(cx: &mut TestAppContext) {
    let conflicted = Conflicted::boot_with_autosave("typing_in_a_conflicted_file", true, cx);
    let harness = &conflicted.harness;
    harness.update_focused_editor(cx, |state, window, cx| {
        state.set_cursor_position(Position::new(0, 0), window, cx);
    });
    let counts = harness.measure(cx, type_characters);
    assert!(harness.focused_text(cx).starts_with(&"a".repeat(STEPS)));
    check_no_more_than("typing_single_pane", &without_bars(counts));
    let counts = harness.measure(cx, |cx, _| {
        cx.executor().advance_clock(SETTLE);
    });
    assert_eq!(counts.get("ConflictBar"), None, "{counts:?}");
    assert_eq!(conflicted.bars(cx), 2);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn scrolling_a_conflicted_file(cx: &mut TestAppContext) {
    let conflicted = Conflicted::boot("scrolling_a_conflicted_file", cx);
    let counts = conflicted.harness.measure(cx, scroll_editor);
    assert!(
        counts.get("editor_pane").copied().unwrap_or(0) > 0,
        "the scroll did not reach the editor: {counts:?}"
    );
    check_no_more_than("scrolling_the_editor", &without_bars(counts));
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_file_is_staged_once_its_last_conflict_is_resolved(cx: &mut TestAppContext) {
    let conflicted = Conflicted::boot("a_file_is_staged_once_its_last_conflict_is_resolved", cx);
    let window = conflicted.harness.window;
    let original = conflicted.harness.focused_text(cx);
    assert_eq!(conflicted.row(cx), 1, "opening shows the first conflict");

    cx.dispatch_action(window, AcceptCurrentConflictSide);
    settle(cx);
    assert_eq!(conflicted.bars(cx), 1);
    conflicted.save(cx);
    assert!(conflicted.unmerged(), "one conflict is left");

    cx.dispatch_action(window, NextConflict);
    cx.run_until_parked();
    cx.dispatch_action(window, AcceptBothConflictSides);
    settle(cx);
    let both = "const B: &str = \"ours\";\nconst B: &str = \"theirs\";\n";
    let text = conflicted.harness.focused_text(cx);
    assert!(text.contains("const A: &str = \"ours\";") && text.ends_with(both));
    assert_eq!(conflicted.bars(cx), 0);
    assert!(conflicted.unmerged(), "not saved yet");
    conflicted.save(cx);
    assert!(!conflicted.unmerged());
    assert_eq!(conflicted.staged(), text);

    // Undo brings the conflicts back one by one, also after the file was staged. Saving them
    // does not stage them.
    cx.dispatch_action(window, Undo);
    settle(cx);
    assert_eq!(conflicted.bars(cx), 1);
    conflicted.save(cx);
    assert_eq!(conflicted.staged(), text);
    cx.dispatch_action(window, Undo);
    settle(cx);
    assert_eq!(conflicted.harness.focused_text(cx), original);
    assert_eq!(conflicted.bars(cx), 2);

    cx.dispatch_action(window, NextConflict);
    cx.dispatch_action(window, AcceptIncomingConflictSide);
    settle(cx);
    assert_eq!(conflicted.bars(cx), 1);
}

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_file_resolved_by_hand_is_not_staged(cx: &mut TestAppContext) {
    let conflicted = Conflicted::boot("a_file_resolved_by_hand_is_not_staged", cx);
    conflicted
        .harness
        .update_focused_editor(cx, |state, window, cx| {
            let len = state.text().len();
            state.apply_edits(&[(0..len, String::from("by hand\n"))], window, cx);
        });
    settle(cx);
    assert_eq!(conflicted.bars(cx), 0);
    conflicted.save(cx);
    assert!(conflicted.unmerged());
}

/// Text that only looks like a conflict stays plain text.
#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn markers_in_a_file_without_conflict_have_no_buttons(cx: &TestAppContext) {
    let conflicted = Conflicted::boot("markers_in_a_file_without_conflict_have_no_buttons", cx);
    let main = conflicted.project.join("src/main.rs");
    conflicted.harness.update_workspace(cx, |ws, window, cx| {
        ws.preview_file(main, true, None, window, cx);
    });
    conflicted
        .harness
        .update_focused_editor(cx, |state, window, cx| {
            let block = String::from("<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n");
            state.apply_edits(&[(0..0, block)], window, cx);
        });
    settle(cx);
    assert!(conflicted.harness.focused_text(cx).starts_with("<<<<<<<"));
    assert_eq!(conflicted.bars(cx), 0);
}
