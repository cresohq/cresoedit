//! A run that ends without delivering its work never deletes it.

use std::fs;
use std::path::Path;

use creso_github::{GhCli, IssueState, IssueSummary};
use creso_pilot::{FinishMode, MergedRemoteBranch, ResultKind};

use super::super::ops::{Finish, FinishOutcome, finish_issue};
use super::super::prepare::tests::{git, setup};
use super::super::prepare::{Checkout, Prepared, prepare_checkout};
use super::clean_up_unfinished;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Ends a run whose agent said `report`. `gh` cannot run, as without a network.
fn end_run(checkout: &Checkout, report: &str) -> Result<ResultKind, &'static str> {
    let missing = checkout.project.join("no-gh-here");
    let outcome = finish_issue(&Finish {
        project: checkout.project.clone(),
        gh: Some(GhCli::new(missing, None)),
        issue: IssueSummary {
            number: checkout.issue,
            title: String::from("Add x"),
            body: String::new(),
            labels: Vec::new(),
            created_at: String::new(),
            url: String::new(),
            state: IssueState::Open,
        },
        base: checkout.base.clone(),
        branch: checkout.branch.clone(),
        worktree: checkout.worktree.clone(),
        mode: FinishMode::OpenPr,
        merged_remote_branch: MergedRemoteBranch::default(),
        final_text: report.to_owned(),
        provider: None,
        chat_id: None,
    });
    match outcome {
        FinishOutcome::Done(finished) => Ok(finished.result.kind),
        FinishOutcome::MergeConflict => Err("nothing was merged"),
    }
}

fn commit(worktree: &Path) -> TestResult {
    fs::write(worktree.join("done.txt"), "agent work\n")?;
    git(worktree, &["add", "done.txt"])?;
    git(worktree, &["commit", "--quiet", "-m", "agent work"])?;
    Ok(())
}

fn continues(checkout: &Checkout) -> Result<bool, String> {
    prepare_checkout(checkout).map(|Prepared { continues, .. }| continues)
}

#[test]
fn a_failed_run_keeps_uncommitted_work_for_the_next_one() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    let edit = checkout.worktree.join("edit.txt");
    fs::write(&edit, "agent work\n")?;

    // The turn ended early: nothing was committed or reported.
    assert_eq!(end_run(&checkout, "Still working.")?, ResultKind::Failed);

    assert!(continues(&checkout)?);
    assert_eq!(fs::read_to_string(&edit)?, "agent work\n");
    Ok(())
}

#[test]
fn a_blocked_run_keeps_its_commits_for_the_next_one() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    prepare_checkout(&checkout)?;
    commit(&checkout.worktree)?;

    let kind = end_run(&checkout, "PILOT-RESULT: blocked\nPILOT-CHECKS: failed")?;
    assert_eq!(kind, ResultKind::Blocked);
    assert!(!checkout.worktree.exists());

    assert!(continues(&checkout)?);
    assert!(checkout.worktree.join("done.txt").is_file());
    Ok(())
}

#[test]
fn only_a_run_without_work_leaves_nothing_behind() -> TestResult {
    let root = tempfile::tempdir()?;
    let checkout = setup(root.path())?;
    let clean_up = || {
        clean_up_unfinished(
            &checkout.project,
            &checkout.worktree,
            &checkout.branch,
            &checkout.base,
        );
        git(&checkout.project, &["branch", "--list", &checkout.branch])
    };

    prepare_checkout(&checkout)?;
    assert_eq!(clean_up()?, "");
    assert!(!checkout.worktree.exists());

    prepare_checkout(&checkout)?;
    commit(&checkout.worktree)?;
    assert_ne!(clean_up()?, "");
    assert!(!checkout.worktree.exists());
    Ok(())
}
