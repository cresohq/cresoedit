//! The commit box while a commit runs: a slow hook gives the user time to write the next message.
//!
//! These check behavior, not render counts, so they have no baseline entry.
#![expect(
    clippy::panic,
    reason = "test scenario: a broken fixture must fail the scenario"
)]

use creso_core::PostCommitCommand;
use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};

/// Commits the changed file with "First", types `meanwhile` before the commit is done, and
/// returns the text of the commit box afterwards.
fn box_after_commit(name: &str, meanwhile: Option<&str>, cx: &TestAppContext) -> String {
    let harness = Harness::boot(name, OpenFile::Main, cx);
    let root = harness.read_workspace(cx, |ws, _| ws.root_git_repo_root());
    let Some(root) = root else {
        panic!("the fixture has no repository");
    };
    let Some(repo) = harness.read_workspace(cx, |ws, _| ws.git_repo_for_root(&root)) else {
        panic!("the fixture has no repository");
    };
    let input = harness.read_workspace(cx, |ws, _| ws.git_commit_input_for_root(&root).cloned());
    let Some(input) = input else {
        panic!("the repository has no commit box");
    };
    #[expect(clippy::disallowed_methods, reason = "test: changes a file to commit")]
    let written = std::fs::write(root.join("README.md"), "changed\n");
    assert!(written.is_ok(), "{written:?}");
    let prepared = repo
        .set_local_identity("Perf", "perf@example.invalid")
        .and_then(|()| repo.stage_files(&[String::from("README.md")]));
    assert!(prepared.is_ok(), "{prepared:?}");
    harness.update_workspace(cx, |ws, window, cx| ws.refresh_git_async(window, cx));
    cx.run_until_parked();
    harness.update_workspace(cx, |ws, window, cx| {
        input.update(cx, |input, cx| input.set_value("First", window, cx));
        ws.git_commit_with_post_async(root.clone(), PostCommitCommand::None, window, cx);
        if let Some(text) = meanwhile {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
    });
    cx.run_until_parked();
    let subject = harness.read_workspace(cx, |ws, _| {
        ws.git.history.first().map(|commit| commit.subject.clone())
    });
    assert_eq!(subject.as_deref(), Some("First"));
    harness.read_workspace(cx, |_, cx| input.read(cx).value().to_string())
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_commit_clears_its_message(cx: &TestAppContext) {
    assert_eq!(box_after_commit("commit_clears_box", None, cx), "");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_message_typed_during_a_commit_stays(cx: &TestAppContext) {
    let text = box_after_commit("commit_keeps_next", Some("Second"), cx);
    assert_eq!(text, "Second");
}
