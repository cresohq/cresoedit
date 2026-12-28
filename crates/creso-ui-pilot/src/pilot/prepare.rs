//! Preparing an issue's worktree (blocking, on the background executor).
//!
//! A fresh issue starts on a new branch from the latest base branch. Work an earlier run left
//! behind (a stopped run, also across a restart, or a run that ended without a result) is never
//! overwritten: when the issue's worktree holds uncommitted changes or commits that are not on
//! the base branch, or its local issue branch has such commits, the run continues on that work
//! like a retry. A leftover worktree without any work is replaced.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use creso_git::GitRepo;
use creso_github::GhCli;
use creso_pilot::{RunJournal, WORKING_LABEL, holds_work, plan_issue_restore};

use super::kept_work::is_uncommitted;
use super::ops::{REMOTE, delete_local_branch, git_lock, remove_worktree_dir};

/// Inputs of [`prepare_issue`].
pub(super) struct Prepare {
    pub(super) gh: GhCli,
    /// Record of this process's runs, which learns who labeled the issue.
    pub(super) journal: Arc<RunJournal>,
    /// Link of the issue.
    pub(super) url: String,
    pub(super) pickup: String,
    pub(super) checkout: Checkout,
}

/// Where and how the issue's worktree is created.
pub(super) struct Checkout {
    pub(super) project: PathBuf,
    pub(super) issue: u64,
    pub(super) base: String,
    pub(super) branch: String,
    pub(super) worktree: PathBuf,
    /// The run continues an earlier one (retry or stopped run): keep its work (existing
    /// worktree, else the issue branch).
    pub(super) retry: bool,
    /// Chat title, names a new issue branch on retry.
    pub(super) chat_title: String,
}

/// A prepared worktree.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Prepared {
    /// Branch the worktree is on.
    pub(super) branch: String,
    /// The worktree continues work of an earlier run.
    pub(super) continues: bool,
}

/// Labels the issue as in progress and creates its worktree (see [`prepare_checkout`]). An error is
/// posted on the issue, so it stays English in every interface language.
pub(super) fn prepare_issue(input: &Prepare) -> Result<Prepared, String> {
    let number = input.checkout.issue;
    input
        .gh
        .edit_issue_labels(number, &[WORKING_LABEL], &[input.pickup.as_str()])
        .map_err(|err| err.to_string())?;
    record_labeling(&input.gh, &input.journal, number, &input.url);
    prepare_checkout(&input.checkout)
}

/// How often the label event is looked up: GitHub may list it a moment after the edit.
const LABELING_ATTEMPTS: u32 = 3;
const LABELING_PAUSE: Duration = Duration::from_millis(500);

/// Records which GitHub event labeled the issue for this run, so an issue left behind by a crash
/// can be told apart from one someone else took since. The run goes on without it.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(super) fn record_labeling(gh: &GhCli, journal: &RunJournal, number: u64, url: &str) {
    for attempt in 1..=LABELING_ATTEMPTS {
        match gh.labeling(number, url, WORKING_LABEL) {
            Ok(Some(event)) => {
                if let Err(err) = journal.set_labeling(number, event) {
                    tracing::warn!(%err, issue = number, "Could not record the running Pilot issue");
                }
                return;
            }
            Ok(None) => tracing::debug!(issue = number, "The label event is not listed yet"),
            Err(err) => {
                tracing::warn!(%err, issue = number, "Could not look up the issue's label event");
            }
        }
        if attempt < LABELING_ATTEMPTS {
            thread::sleep(LABELING_PAUSE);
        }
    }
}

/// Creates the issue's worktree from the latest base branch, or continues the work an earlier
/// run left (always on retry; otherwise when there is work to keep).
pub(super) fn prepare_checkout(input: &Checkout) -> Result<Prepared, String> {
    let repo = GitRepo::discover(&input.project).map_err(|err| err.to_string())?;
    let _git = git_lock();
    repo.fetch_branch(REMOTE, &input.base)
        .map_err(|err| format!("Could not fetch {}: {err}", input.base))?;
    let leftover = if input.retry {
        Leftover::Work
    } else {
        leftover(&repo, input)
    };
    match leftover {
        Leftover::Work => {
            tracing::info!(
                issue = input.issue,
                "Creso Pilot continues the work an earlier run left"
            );
            let branch = prepare_continued(&repo, input)?;
            return Ok(Prepared {
                branch,
                continues: true,
            });
        }
        Leftover::Empty { worktree, branch } => {
            if worktree {
                remove_worktree_dir(&repo, &input.worktree);
            }
            // A branch Git still lists as checked out (folder gone) cannot be deleted.
            make_room(&repo, input)?;
            if let Some(branch) = branch {
                delete_local_branch(&repo, &branch);
            }
        }
        Leftover::Nothing => make_room(&repo, input)?,
    }
    repo.prepare_worktree(
        &input.worktree,
        &input.branch,
        &format!("{REMOTE}/{}", input.base),
    )
    .map_err(|err| format!("Could not create the worktree: {err}"))?;
    Ok(Prepared {
        branch: input.branch.clone(),
        continues: false,
    })
}

/// What an earlier run of the issue left behind.
#[derive(Debug)]
enum Leftover {
    Nothing,
    /// Uncommitted changes or commits that are not on the base branch (also when they could
    /// not be checked): continued, never removed.
    Work,
    /// A worktree and/or a local issue branch without any work: removed before starting.
    Empty {
        worktree: bool,
        branch: Option<String>,
    },
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn leftover(repo: &GitRepo, input: &Checkout) -> Leftover {
    let upstream = format!("{REMOTE}/{}", input.base);
    let worktree = input.worktree.join(".git").exists();
    if worktree {
        let Ok(repo) = GitRepo::discover(&input.worktree) else {
            return Leftover::Work;
        };
        let (Ok(status), Ok(ahead)) = (repo.status(), repo.commits_ahead_of(&upstream)) else {
            return Leftover::Work;
        };
        if holds_work(is_uncommitted(&status), ahead) {
            return Leftover::Work;
        }
    }
    // The issue's own branch, also when the worktree was switched to another one (only that
    // branch is ever deleted).
    let Ok(branch) = local_issue_branch(repo, input) else {
        return Leftover::Work;
    };
    if let Some(branch) = branch.as_deref()
        && !matches!(repo.commits_ahead(branch, &upstream), Ok(0))
    {
        return Leftover::Work;
    }
    if worktree || branch.is_some() {
        Leftover::Empty { worktree, branch }
    } else {
        Leftover::Nothing
    }
}

/// The issue's local branch (`pilot/<number>-…`), whatever its title.
fn local_issue_branch(repo: &GitRepo, input: &Checkout) -> Result<Option<String>, String> {
    let branches = repo.branches().map_err(|err| {
        tracing::warn!(%err, "Creso Pilot could not list the branches");
        err.to_string()
    })?;
    let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
    let plan = plan_issue_restore(input.issue, &input.chat_title, &names, REMOTE, &input.base);
    Ok((plan.start_point == plan.branch).then_some(plan.branch))
}

/// Reuses the issue's worktree when it is still there (on a detached HEAD: named after the
/// issue branch), else recreates it on the issue branch (local, then pushed, else new from the
/// base branch).
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn prepare_continued(repo: &GitRepo, input: &Checkout) -> Result<String, String> {
    if input.worktree.join(".git").exists()
        && let Ok(worktree) = GitRepo::discover(&input.worktree)
    {
        let current = worktree
            .branches()
            .inspect_err(|err| tracing::warn!(%err, "Could not read the branch of a worktree"))
            .ok()
            .and_then(|branches| branches.into_iter().find(|b| b.is_current))
            .map(|branch| branch.name);
        return Ok(current
            .or_else(|| local_issue_branch(repo, input).ok().flatten())
            .unwrap_or_else(|| input.branch.clone()));
    }
    let branches = repo.branches().map_err(|err| err.to_string())?;
    let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
    let plan = plan_issue_restore(input.issue, &input.chat_title, &names, REMOTE, &input.base);
    if let Some(branch) = plan.fetch.as_deref().filter(|b| *b != input.base) {
        repo.fetch_branch(REMOTE, branch)
            .map_err(|err| format!("Could not fetch {branch}: {err}"))?;
    }
    make_room(repo, input)?;
    repo.prepare_worktree(&input.worktree, &plan.branch, &plan.start_point)
        .map_err(|err| format!("Could not create the worktree: {err}"))?;
    Ok(plan.branch)
}

/// Makes room for the new worktree: creates its parent folder and forgets a worktree Git still
/// lists although its folder is gone.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn make_room(repo: &GitRepo, input: &Checkout) -> Result<(), String> {
    if let Some(parent) = input.worktree.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    if !input.worktree.exists() {
        let _ = repo.remove_worktree(&input.worktree);
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests;
