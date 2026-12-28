//! Blocking `gh` and Git steps of a Pilot run. Every function here runs on the background
//! executor; none touches the user's checkout (only linked worktrees outside the project).
//!
//! Parallel runs share the repository's refs and worktree list: steps that fetch, add or remove
//! worktrees, merge, or push hold [`git_lock`] so two runs never update the same ref at once.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use creso_agents::ProviderId;
use creso_core::clock::unix_secs;
use creso_git::{GitErrorCode, GitRepo};
use creso_github::{GhCli, GhError, IssueSummary, RepoInfo, detect_gh};
use creso_pilot::{
    BLOCKED_LABEL, FAILED_LABEL, FinishFacts, FinishMode, FinishPlan, IssueResult,
    MergedRemoteBranch, Platform, QueueEntry, QueueLoadFailure, ResultKind, WORKING_LABEL,
    build_queue, deletes_remote_branch, other_platform, parse_agent_report, parse_dependencies,
    plan_finish, remote_branch_already_gone,
};

use super::kept_work::clean_up_unfinished;

pub(super) const REMOTE: &str = "origin";

/// Why a run could not deliver its work without `gh`.
const GH_NOT_READY: &str = "The GitHub CLI (gh) is not signed in or could not be reached. The agent's work is kept: Retry continues it.";

static GIT_LOCK: Mutex<()> = Mutex::new(());

/// Serializes the ref-updating Git steps of all Pilot runs (fetch, worktree add/remove, merge,
/// push). A panic in another holder does not block the others.
pub(super) fn git_lock() -> MutexGuard<'static, ()> {
    GIT_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Loads the queue for `label` and the repository info (default branch).
pub(super) fn load_queue(
    gh: &GhCli,
    label: &str,
    repo: Option<RepoInfo>,
) -> Result<(Vec<QueueEntry>, RepoInfo), QueueLoadFailure> {
    let issues = gh
        .open_issues_with_label(label)
        .map_err(|err| QueueLoadFailure::from_gh_error(&err))?;
    // Only the referenced dependencies are looked up (works for repositories of any size).
    let deps: BTreeSet<u64> = issues
        .iter()
        .flat_map(|issue| parse_dependencies(&issue.body))
        .collect();
    let deps: Vec<u64> = deps.into_iter().collect();
    let open: BTreeSet<u64> = gh.open_among(&deps).into_iter().collect();
    let repo = match repo {
        Some(repo) => repo,
        None => gh
            .repo_info()
            .map_err(|err| QueueLoadFailure::from_gh_error(&err))?,
    };
    let queue = build_queue(issues, &open, Platform::current())
        .into_iter()
        .filter(|entry| !entry.issue.has_label(WORKING_LABEL))
        .collect();
    Ok((queue, repo))
}

/// The branch issues start from: the Pilot setting, else the repository's default branch.
pub(super) fn base_branch(setting: Option<&str>, repo: Option<&RepoInfo>) -> String {
    setting
        .filter(|branch| !branch.trim().is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| repo.map(|repo| repo.default_branch.clone()))
        .filter(|branch| !branch.trim().is_empty())
        .unwrap_or_else(|| String::from("main"))
}

/// Checks that `base` can be fetched from the remote before an issue is taken, so a base branch
/// that was never pushed stops the Pilot with a clear message instead of failing issues.
pub(super) fn check_base(project: &Path, base: &str) -> Result<(), QueueLoadFailure> {
    let repo = GitRepo::discover(project).map_err(|err| {
        QueueLoadFailure::BaseBranch(tr!("pilot.ops.could_not_open_the_git_repository", err))
    })?;
    let _git = git_lock();
    repo.fetch_branch(REMOTE, base)
        .map_err(|err| QueueLoadFailure::BaseBranch(base_fetch_error(base, &err.to_string())))
}

fn base_fetch_error(base: &str, err: &str) -> String {
    if err.contains("couldn't find remote ref") {
        tr!("pilot.ops.the_base_branch_is_not_on", base, remote = REMOTE)
    } else {
        tr!("pilot.ops.could_not_fetch_the_base_branch", base, err)
    }
}

/// Inputs of [`finish_issue`].
pub(super) struct Finish {
    pub(super) project: PathBuf,
    /// `None` when `gh` was not ready at the last check: [`finish_issue`] looks again.
    pub(super) gh: Option<GhCli>,
    pub(super) issue: IssueSummary,
    pub(super) base: String,
    pub(super) branch: String,
    pub(super) worktree: PathBuf,
    pub(super) mode: FinishMode,
    /// What happens to the issue branch on the remote after merging into the base branch.
    pub(super) merged_remote_branch: MergedRemoteBranch,
    pub(super) final_text: String,
    pub(super) provider: Option<ProviderId>,
    pub(super) chat_id: Option<String>,
}

/// Result of [`finish_issue`]. Its details are saved, posted on the issue, and given to the agent
/// of a retry, so they stay English in every interface language.
pub(super) enum FinishOutcome {
    /// The issue ended (done, blocked, or failed).
    Done(Finished),
    /// Merging into the base branch conflicted: nothing was recorded, labeled, or removed.
    MergeConflict,
}

/// A recorded end of an issue.
pub(super) struct Finished {
    pub(super) result: IssueResult,
    /// The agent's manual test section, when the issue was done.
    pub(super) manual_test: Option<String>,
}

/// Checks the agent's work, opens the PR or merges, labels the issue, and removes the worktree.
/// Work that was not delivered stays (see [`clean_up_unfinished`]). A merge conflict changes
/// nothing, so the agent can resolve it in the same worktree.
pub(super) fn finish_issue(input: &Finish) -> FinishOutcome {
    let Some(gh) = input.gh.clone().or_else(|| signed_in_gh(&input.project)) else {
        clean_up_unfinished(&input.project, &input.worktree, &input.branch, &input.base);
        return FinishOutcome::Done(Finished {
            result: result(
                input,
                ResultKind::Failed,
                input.issue.url.clone(),
                GH_NOT_READY.to_owned(),
            ),
            manual_test: None,
        });
    };
    let gh = &gh;
    let report = parse_agent_report(&input.final_text);
    let number = input.issue.number;
    let worktree = GitRepo::discover(&input.worktree).map_err(|err| err.to_string());
    let upstream = format!("{REMOTE}/{}", input.base);
    let facts = FinishFacts {
        report: report.clone(),
        blocked_label: noted(number, "read its labels", gh.issue(number))
            .is_some_and(|issue| issue.has_label(BLOCKED_LABEL)),
        finish: input.mode,
        pr: noted(number, "look for its PR", gh.prs_for_branch(&input.branch))
            .and_then(|prs| prs.into_iter().next())
            .map(|pr| (pr.state, pr.url)),
        commits_ahead: worktree.as_ref().map_err(Clone::clone).and_then(|repo| {
            repo.commits_ahead_of(&upstream)
                .map_err(|err| err.to_string())
        }),
    };
    let worktree = worktree.as_ref().ok();
    let plan = plan_finish(&facts);
    let merging = plan == FinishPlan::MergeIntoBase;
    let outcome = match plan {
        FinishPlan::Blocked => {
            change_labels(gh, number, &[BLOCKED_LABEL], &[WORKING_LABEL]);
            Ok((
                ResultKind::Blocked,
                input.issue.url.clone(),
                String::from("Question posted on the issue."),
            ))
        }
        FinishPlan::PrExists { url, merged } => {
            change_labels(gh, number, &[], &[WORKING_LABEL]);
            let kind = if merged {
                ResultKind::Merged
            } else {
                ResultKind::PrOpen
            };
            Ok((kind, url, String::new()))
        }
        FinishPlan::PushAndOpenPr => open_pr(input, gh, worktree, report.manual_test.as_deref()),
        FinishPlan::MergeIntoBase => match merge_into_base(input, gh, worktree) {
            Merge::Conflict => return FinishOutcome::MergeConflict,
            Merge::Done(outcome) => outcome,
        },
        FinishPlan::Fail(reason) => Err(reason),
    };
    let done = outcome.is_ok();
    let (kind, url, mut detail) = outcome.unwrap_or_else(|reason| {
        mark_failed(gh, number, &reason);
        (ResultKind::Failed, input.issue.url.clone(), reason)
    });
    if done && kind != ResultKind::Blocked {
        clean_up_delivered(&input.project, &input.worktree, &input.branch);
    } else {
        clean_up_unfinished(&input.project, &input.worktree, &input.branch, &input.base);
    }
    if deletes_remote_branch(input.mode, merging && done, input.merged_remote_branch)
        && let Err(err) = delete_remote_issue_branch(&input.project, &input.branch)
    {
        // The issue still counts as merged; the result only mentions the leftover branch.
        tracing::warn!(%err, branch = %input.branch, "Creso Pilot could not delete the remote branch");
        detail = format!("{detail} {err}");
    }
    FinishOutcome::Done(Finished {
        result: result(input, kind, url, detail),
        manual_test: if done && kind != ResultKind::Blocked {
            report.manual_test
        } else {
            None
        },
    })
}

fn result(input: &Finish, kind: ResultKind, url: String, detail: String) -> IssueResult {
    IssueResult {
        issue: input.issue.number,
        title: input.issue.title.clone(),
        kind,
        url: Some(url).filter(|url| !url.is_empty()),
        detail,
        provider: input.provider,
        finished_at: unix_secs(),
        chat_id: input.chat_id.clone(),
    }
}

/// The GitHub CLI when it is signed in now. A check that ran while the network was down says it
/// is not, so the end of a run never relies on the last one.
fn signed_in_gh(project: &Path) -> Option<GhCli> {
    let binary = detect_gh().ready_binary()?.to_path_buf();
    Some(GhCli::new(binary, Some(project.to_path_buf())))
}

type Outcome = Result<(ResultKind, String, String), String>;

fn open_pr(
    input: &Finish,
    gh: &GhCli,
    worktree: Option<&GitRepo>,
    manual_test: Option<&str>,
) -> Outcome {
    let repo = worktree.ok_or_else(|| String::from("The worktree is gone."))?;
    repo.push_head_to(REMOTE, &input.branch)
        .map_err(|err| format!("Could not push {}: {err}", input.branch))?;
    let by = input.provider.map_or("an agent", ProviderId::display_name);
    let body = format!(
        "Closes #{}\n\nOpened by Creso Pilot for {by}.\n\n{}",
        input.issue.number,
        manual_test.unwrap_or_default()
    );
    let url = gh
        .pr_create(&input.branch, &input.base, &input.issue.title, &body)
        .map_err(|err| format!("Could not open the PR: {err}"))?;
    change_labels(gh, input.issue.number, &[], &[WORKING_LABEL]);
    Ok((ResultKind::PrOpen, url, String::new()))
}

/// How merging into the base branch went.
enum Merge {
    Done(Outcome),
    /// The base branch moved on (other runs merged first) and conflicts with the issue branch.
    Conflict,
}

fn merge_into_base(input: &Finish, gh: &GhCli, worktree: Option<&GitRepo>) -> Merge {
    let Some(repo) = worktree else {
        return Merge::Done(Err(String::from("The worktree is gone.")));
    };
    let pushed = {
        let _git = git_lock();
        merge_and_push(repo, input)
    };
    match pushed {
        Ok(()) => Merge::Done(Ok(merged(input, gh))),
        Err(MergeError::Conflict) => Merge::Conflict,
        Err(MergeError::Other(reason)) => Merge::Done(Err(reason)),
    }
}

enum MergeError {
    Conflict,
    Other(String),
}

/// Fetches the latest base branch, merges it into the issue branch, and pushes the result to
/// the base branch. A conflict aborts the merge and leaves the worktree as it was.
fn merge_and_push(repo: &GitRepo, input: &Finish) -> Result<(), MergeError> {
    let upstream = format!("{REMOTE}/{}", input.base);
    repo.fetch_branch(REMOTE, &input.base)
        .map_err(|err| MergeError::Other(format!("Could not fetch {}: {err}", input.base)))?;
    if let Err(err) = repo.merge_branch(&upstream) {
        if let Err(err) = repo.abort_merge() {
            tracing::warn!(%err, "Creso Pilot could not undo a failed merge");
        }
        return Err(if err.code() == GitErrorCode::Conflict {
            MergeError::Conflict
        } else {
            MergeError::Other(format!("Merging {} needs a person: {err}", input.base))
        });
    }
    repo.push_head_to(REMOTE, &input.base)
        .map_err(|err| MergeError::Other(format!("Could not push to {}: {err}", input.base)))
}

/// Closes the merged issue and describes the result.
fn merged(input: &Finish, gh: &GhCli) -> (ResultKind, String, String) {
    let number = input.issue.number;
    let comment = format!("Merged into `{}` by Creso Pilot.", input.base);
    noted(number, "comment", gh.issue_comment(number, &comment));
    let detail = match gh.close_issue(number) {
        Ok(()) => format!("Merged into {}.", input.base),
        Err(err) => {
            // The merge counts; the result tells the user what is left to do.
            tracing::warn!(issue = number, %err, "Creso Pilot could not close the issue");
            format!("Merged into {}. The issue is still open: {err}", input.base)
        }
    };
    change_labels(gh, number, &[], &[WORKING_LABEL]);
    (ResultKind::Merged, input.issue.url.clone(), detail)
}

/// Queues a failed issue again: the pickup label replaces the failed label.
pub(super) fn requeue_failed(gh: &GhCli, number: u64, pickup: &str) -> Result<(), String> {
    // An issue for another platform keeps its labels (the other machine's Pilot owns it).
    let issue = gh
        .issue(number)
        .map_err(|err| tr!("pilot.ops.could_not_queue_again", number, err))?;
    if let Some(platform) = other_platform(&issue, Platform::current()) {
        return Err(tr!(
            "pilot.ops.labeled_for_another_platform",
            number,
            platform = platform.label()
        ));
    }
    // A run that ended while `gh` was not ready still has the working label.
    let ended: Vec<&str> = [FAILED_LABEL, WORKING_LABEL]
        .into_iter()
        .filter(|label| issue.has_label(label))
        .collect();
    gh.edit_issue_labels(number, &[pickup], &ended)
        .map_err(|err| tr!("pilot.ops.could_not_queue_again", number, err))
}

/// The answer of a GitHub step the run can go on without. A failure is logged.
fn noted<T>(number: u64, step: &str, result: Result<T, GhError>) -> Option<T> {
    result
        .inspect_err(|err| {
            tracing::warn!(issue = number, step, %err, "A Creso Pilot step on the issue failed");
        })
        .ok()
}

fn change_labels(gh: &GhCli, number: u64, add: &[&str], remove: &[&str]) {
    noted(
        number,
        "change its labels",
        gh.edit_issue_labels(number, add, remove),
    );
}

/// Labels a failed issue so it is not picked again, and explains why on the issue.
pub(super) fn mark_failed(gh: &GhCli, number: u64, reason: &str) {
    change_labels(gh, number, &[FAILED_LABEL], &[WORKING_LABEL]);
    let comment = format!("Creso Pilot could not finish this issue: {reason}");
    noted(number, "comment", gh.issue_comment(number, &comment));
}

/// Gives the issue back to the queue (Stop / Pause while waiting, or left behind by a crash).
pub(super) fn requeue_stopped(gh: &GhCli, number: u64, pickup: &str) -> Result<(), GhError> {
    gh.edit_issue_labels(number, &[pickup], &[WORKING_LABEL])
}

/// Removes the worktree and the local issue branch of a run whose work is on the remote.
fn clean_up_delivered(project: &Path, worktree: &Path, branch: &str) {
    let repo = match GitRepo::discover(project) {
        Ok(repo) => repo,
        Err(err) => {
            tracing::warn!(%err, "Creso Pilot could not remove a finished worktree");
            return;
        }
    };
    let _git = git_lock();
    remove_worktree_dir(&repo, worktree);
    delete_local_branch(&repo, branch);
}

/// Deletes an issue branch that is not needed any more.
pub(super) fn delete_local_branch(repo: &GitRepo, branch: &str) {
    if let Err(err) = repo.delete_branch(branch, true) {
        tracing::warn!(%err, branch, "Creso Pilot could not delete a local branch");
    }
}

/// Deletes the merged issue branch on the remote. A branch that is not on the remote (never
/// pushed, or already deleted) counts as deleted.
fn delete_remote_issue_branch(project: &Path, branch: &str) -> Result<(), String> {
    let remote_branch = format!("{REMOTE}/{branch}");
    let failed = |err: &dyn std::fmt::Display| {
        format!("Could not delete the remote branch {remote_branch}: {err}")
    };
    let repo = GitRepo::discover(project).map_err(|err| failed(&err))?;
    let _git = git_lock();
    match repo.delete_remote_branch(&remote_branch) {
        Ok(()) => Ok(()),
        Err(err) if remote_branch_already_gone(&err.to_string()) => Ok(()),
        Err(err) => Err(failed(&err)),
    }
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(super) fn remove_worktree_dir(repo: &GitRepo, worktree: &Path) {
    if let Err(err) = repo.remove_worktree(worktree) {
        tracing::debug!(%err, "Removing the Pilot worktree through git failed");
    }
    if worktree.exists()
        && let Err(err) = fs::remove_dir_all(worktree)
    {
        tracing::warn!(%err, worktree = %worktree.display(), "Could not remove a Pilot worktree");
    }
}

#[cfg(test)]
mod tests {
    use creso_github::RepoInfo;

    use super::{base_branch, base_fetch_error};

    fn repo(default_branch: &str) -> RepoInfo {
        RepoInfo {
            name_with_owner: String::from("o/r"),
            default_branch: default_branch.to_owned(),
        }
    }

    #[test]
    fn base_prefers_the_setting_then_the_default_branch() {
        assert_eq!(
            base_branch(Some("nightshift"), Some(&repo("main"))),
            "nightshift"
        );
        assert_eq!(base_branch(Some("  "), Some(&repo("develop"))), "develop");
        assert_eq!(base_branch(None, Some(&repo(""))), "main");
        assert_eq!(base_branch(None, None), "main");
    }

    #[test]
    fn unpushed_base_gets_a_clear_message() {
        let missing = base_fetch_error(
            "nightshift",
            "git fetch failed: fatal: couldn't find remote ref nightshift",
        );
        assert_eq!(
            missing,
            "The base branch nightshift is not on origin. Push it, then press Play again."
        );
        let offline = base_fetch_error("main", "Could not resolve host");
        assert!(offline.starts_with("Could not fetch the base branch main"));
    }
}
