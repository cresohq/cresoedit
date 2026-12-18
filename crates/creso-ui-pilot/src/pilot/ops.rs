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
use creso_git::{GitErrorCode, GitRepo};
use creso_github::{GhCli, IssueSummary, RepoInfo};
use creso_pilot::{
    BLOCKED_LABEL, FAILED_LABEL, FinishFacts, FinishMode, FinishPlan, IssueResult,
    MergedRemoteBranch, Platform, QueueEntry, QueueLoadFailure, ResultKind, WORKING_LABEL,
    build_queue, deletes_remote_branch, other_platform, parse_agent_report, parse_dependencies,
    plan_finish, plan_issue_restore, remote_branch_already_gone,
};

use super::project::now_secs;

const REMOTE: &str = "origin";

static GIT_LOCK: Mutex<()> = Mutex::new(());

/// Serializes the ref-updating Git steps of all Pilot runs (fetch, worktree add/remove, merge,
/// push). A panic in another holder does not block the others.
fn git_lock() -> MutexGuard<'static, ()> {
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
        QueueLoadFailure::BaseBranch(format!("Could not open the Git repository: {err}"))
    })?;
    let _git = git_lock();
    repo.fetch_branch(REMOTE, base)
        .map_err(|err| QueueLoadFailure::BaseBranch(base_fetch_error(base, &err.to_string())))
}

fn base_fetch_error(base: &str, err: &str) -> String {
    if err.contains("couldn't find remote ref") {
        format!("The base branch {base} is not on {REMOTE}. Push it, then press Play again.")
    } else {
        format!("Could not fetch the base branch {base}: {err}")
    }
}

/// Inputs of [`prepare_issue`].
pub(super) struct Prepare {
    pub(super) project: PathBuf,
    pub(super) gh: GhCli,
    pub(super) issue: u64,
    pub(super) pickup: String,
    pub(super) base: String,
    pub(super) branch: String,
    pub(super) worktree: PathBuf,
    /// Retry of a failed run: keep its work (existing worktree, else the issue branch).
    pub(super) retry: bool,
    /// Chat title, names a new issue branch on retry.
    pub(super) chat_title: String,
}

/// Labels the issue as in progress and creates its worktree from the latest base branch (on
/// retry: from the work of the failed run). Returns the branch the worktree is on.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(super) fn prepare_issue(input: &Prepare) -> Result<String, String> {
    input
        .gh
        .edit_issue_labels(input.issue, &[WORKING_LABEL], &[input.pickup.as_str()])
        .map_err(|err| err.to_string())?;
    let repo = GitRepo::discover(&input.project).map_err(|err| err.to_string())?;
    let _git = git_lock();
    repo.fetch_branch(REMOTE, &input.base)
        .map_err(|err| format!("Could not fetch {}: {err}", input.base))?;
    if input.retry {
        return prepare_retry(&repo, input);
    }
    if let Some(parent) = input.worktree.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    repo.prepare_worktree(
        &input.worktree,
        &input.branch,
        &format!("{REMOTE}/{}", input.base),
    )
    .map_err(|err| format!("Could not create the worktree: {err}"))?;
    Ok(input.branch.clone())
}

/// Reuses the issue's worktree when it is still there (the chat was continued by hand), else
/// recreates it on the issue branch (local, then pushed, else new from the base branch).
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn prepare_retry(repo: &GitRepo, input: &Prepare) -> Result<String, String> {
    if input.worktree.join(".git").exists()
        && let Some(branch) = GitRepo::discover(&input.worktree)
            .and_then(|wt| wt.branches())
            .ok()
            .and_then(|branches| branches.into_iter().find(|b| b.is_current))
    {
        return Ok(branch.name);
    }
    let branches = repo.branches().map_err(|err| err.to_string())?;
    let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
    let plan = plan_issue_restore(input.issue, &input.chat_title, &names, REMOTE, &input.base);
    if let Some(branch) = plan.fetch.as_deref().filter(|b| *b != input.base) {
        repo.fetch_branch(REMOTE, branch)
            .map_err(|err| format!("Could not fetch {branch}: {err}"))?;
    }
    if let Some(parent) = input.worktree.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    repo.prepare_worktree(&input.worktree, &plan.branch, &plan.start_point)
        .map_err(|err| format!("Could not create the worktree: {err}"))?;
    Ok(plan.branch)
}

/// Inputs of [`finish_issue`].
pub(super) struct Finish {
    pub(super) project: PathBuf,
    pub(super) gh: GhCli,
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

/// Result of [`finish_issue`].
pub(super) enum FinishOutcome {
    /// The issue ended (done, blocked, or failed) and its worktree was removed.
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
/// A merge conflict changes nothing, so the agent can resolve it in the same worktree.
pub(super) fn finish_issue(input: &Finish) -> FinishOutcome {
    let report = parse_agent_report(&input.final_text);
    let number = input.issue.number;
    let worktree = GitRepo::discover(&input.worktree).ok();
    let upstream = format!("{REMOTE}/{}", input.base);
    let facts = FinishFacts {
        report: report.clone(),
        blocked_label: input
            .gh
            .issue(number)
            .is_ok_and(|issue| issue.has_label(BLOCKED_LABEL)),
        finish: input.mode,
        pr: input
            .gh
            .prs_for_branch(&input.branch)
            .ok()
            .and_then(|prs| prs.into_iter().next())
            .map(|pr| (pr.state, pr.url)),
        commits_ahead: worktree
            .as_ref()
            .and_then(|repo| repo.commits_ahead_of(&upstream).ok())
            .unwrap_or(0),
    };
    let plan = plan_finish(&facts);
    let merging = plan == FinishPlan::MergeIntoBase;
    let outcome = match plan {
        FinishPlan::Blocked => {
            let _ = input
                .gh
                .edit_issue_labels(number, &[BLOCKED_LABEL], &[WORKING_LABEL]);
            Ok((
                ResultKind::Blocked,
                input.issue.url.clone(),
                String::from("Question posted on the issue."),
            ))
        }
        FinishPlan::PrExists { url, merged } => {
            let _ = input.gh.edit_issue_labels(number, &[], &[WORKING_LABEL]);
            let kind = if merged {
                ResultKind::Merged
            } else {
                ResultKind::PrOpen
            };
            Ok((kind, url, String::new()))
        }
        FinishPlan::PushAndOpenPr => {
            open_pr(input, worktree.as_ref(), report.manual_test.as_deref())
        }
        FinishPlan::MergeIntoBase => match merge_into_base(input, worktree.as_ref()) {
            Merge::Conflict => return FinishOutcome::MergeConflict,
            Merge::Done(outcome) => outcome,
        },
        FinishPlan::Fail(reason) => Err(reason),
    };
    let done = outcome.is_ok();
    let (kind, url, mut detail) = outcome.unwrap_or_else(|reason| {
        mark_failed(&input.gh, number, &reason);
        (ResultKind::Failed, input.issue.url.clone(), reason)
    });
    // A failed run keeps its local branch: a retry continues from its commits.
    let branch = if done { input.branch.as_str() } else { "" };
    cleanup(&input.project, &input.worktree, branch);
    if deletes_remote_branch(input.mode, merging && done, input.merged_remote_branch)
        && let Err(err) = delete_remote_issue_branch(&input.project, &input.branch)
    {
        // The issue still counts as merged; the result only mentions the leftover branch.
        tracing::warn!(%err, branch = %input.branch, "Creso Pilot could not delete the remote branch");
        detail = format!("{detail} {err}");
    }
    FinishOutcome::Done(Finished {
        result: IssueResult {
            issue: number,
            title: input.issue.title.clone(),
            kind,
            url: Some(url).filter(|url| !url.is_empty()),
            detail,
            provider: input.provider,
            finished_at: now_secs(),
            chat_id: input.chat_id.clone(),
        },
        manual_test: if done && kind != ResultKind::Blocked {
            report.manual_test
        } else {
            None
        },
    })
}

type Outcome = Result<(ResultKind, String, String), String>;

fn open_pr(input: &Finish, worktree: Option<&GitRepo>, manual_test: Option<&str>) -> Outcome {
    let repo = worktree.ok_or_else(|| String::from("The worktree is gone."))?;
    repo.push_head_to(REMOTE, &input.branch)
        .map_err(|err| format!("Could not push {}: {err}", input.branch))?;
    let by = input.provider.map_or("an agent", ProviderId::display_name);
    let body = format!(
        "Closes #{}\n\nOpened by Creso Pilot for {by}.\n\n{}",
        input.issue.number,
        manual_test.unwrap_or_default()
    );
    let url = input
        .gh
        .pr_create(&input.branch, &input.base, &input.issue.title, &body)
        .map_err(|err| format!("Could not open the PR: {err}"))?;
    let _ = input
        .gh
        .edit_issue_labels(input.issue.number, &[], &[WORKING_LABEL]);
    Ok((ResultKind::PrOpen, url, String::new()))
}

/// How merging into the base branch went.
enum Merge {
    Done(Outcome),
    /// The base branch moved on (other runs merged first) and conflicts with the issue branch.
    Conflict,
}

fn merge_into_base(input: &Finish, worktree: Option<&GitRepo>) -> Merge {
    let Some(repo) = worktree else {
        return Merge::Done(Err(String::from("The worktree is gone.")));
    };
    let pushed = {
        let _git = git_lock();
        merge_and_push(repo, input)
    };
    match pushed {
        Ok(()) => Merge::Done(Ok(merged(input))),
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
        let _ = repo.abort_merge();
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
fn merged(input: &Finish) -> (ResultKind, String, String) {
    let number = input.issue.number;
    let _ = input.gh.issue_comment(
        number,
        &format!("Merged into `{}` by Creso Pilot.", input.base),
    );
    let _ = input.gh.close_issue(number);
    let _ = input.gh.edit_issue_labels(number, &[], &[WORKING_LABEL]);
    (
        ResultKind::Merged,
        input.issue.url.clone(),
        format!("Merged into {}.", input.base),
    )
}

/// Queues a failed issue again: the pickup label replaces the failed label.
pub(super) fn requeue_failed(gh: &GhCli, number: u64, pickup: &str) -> Result<(), String> {
    // An issue for another platform keeps its labels (the other machine's Pilot owns it).
    let issue = gh
        .issue(number)
        .map_err(|err| format!("Could not queue #{number} again: {err}"))?;
    if let Some(platform) = other_platform(&issue, Platform::current()) {
        return Err(format!(
            "#{number} is labeled {}, so Creso Pilot on this machine does not queue it again.",
            platform.label()
        ));
    }
    gh.edit_issue_labels(number, &[pickup], &[FAILED_LABEL])
        .map_err(|err| format!("Could not queue #{number} again: {err}"))
}

/// Labels a failed issue so it is not picked again, and explains why on the issue.
pub(super) fn mark_failed(gh: &GhCli, number: u64, reason: &str) {
    let _ = gh.edit_issue_labels(number, &[FAILED_LABEL], &[WORKING_LABEL]);
    let _ = gh.issue_comment(
        number,
        &format!("Creso Pilot could not finish this issue: {reason}"),
    );
}

/// Gives the issue back to the queue (Stop / Pause while waiting) and removes the given worktree
/// and branch; `None` keeps them for the next run to continue.
pub(super) fn abort_issue(
    gh: Option<&GhCli>,
    project: &Path,
    number: u64,
    pickup: &str,
    remove: Option<(&Path, &str)>,
) {
    if let Some(gh) = gh {
        let _ = gh.edit_issue_labels(number, &[pickup], &[WORKING_LABEL]);
    }
    if let Some((worktree, branch)) = remove {
        cleanup(project, worktree, branch);
    }
}

/// Removes the worktree and the local issue branch (it was pushed if it mattered).
pub(super) fn cleanup(project: &Path, worktree: &Path, branch: &str) {
    let Ok(repo) = GitRepo::discover(project) else {
        return;
    };
    let _git = git_lock();
    remove_worktree_dir(&repo, worktree);
    if !branch.is_empty() {
        let _ = repo.delete_branch(branch, true);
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
fn remove_worktree_dir(repo: &GitRepo, worktree: &Path) {
    if let Err(err) = repo.remove_worktree(worktree) {
        tracing::debug!(%err, "Removing the Pilot worktree through git failed");
    }
    if worktree.exists() {
        let _ = fs::remove_dir_all(worktree);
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
