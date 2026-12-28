//! Deciding how an issue ends once the agent's run is over.

use creso_github::PullRequestState;

use crate::{AgentReport, FinishMode, MergedRemoteBranch, ReportedResult};

/// What the Pilot found after the agent's run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishFacts {
    /// The agent's report.
    pub report: AgentReport,
    /// The issue carries the blocked label.
    pub blocked_label: bool,
    /// Finish mode setting.
    pub finish: FinishMode,
    /// Newest PR for the issue branch (state and URL).
    pub pr: Option<(PullRequestState, String)>,
    /// Commits on the issue branch that are not on the base branch, or why they are unknown.
    pub commits_ahead: Result<u64, String>,
}

/// What the Pilot does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinishPlan {
    /// Record a blocked issue.
    Blocked,
    /// The agent opened (or already merged) a PR.
    PrExists {
        /// PR URL.
        url: String,
        /// The PR is already merged.
        merged: bool,
    },
    /// Push the branch and open the PR on the agent's behalf.
    PushAndOpenPr,
    /// Merge the branch into the base branch.
    MergeIntoBase,
    /// Record a failure with this reason.
    Fail(String),
}

/// Decides the next step from the facts.
pub fn plan_finish(facts: &FinishFacts) -> FinishPlan {
    if facts.blocked_label || facts.report.result == Some(ReportedResult::Blocked) {
        return FinishPlan::Blocked;
    }
    if facts.report.result == Some(ReportedResult::Failed) {
        return FinishPlan::Fail(String::from("The agent could not finish the issue."));
    }
    let no_commits = || {
        FinishPlan::Fail(match &facts.commits_ahead {
            Ok(_) => String::from("No changes were committed."),
            Err(reason) => format!("Could not check the agent's commits: {reason}"),
        })
    };
    let has_commits = facts.commits_ahead.as_ref().is_ok_and(|ahead| *ahead > 0);
    match facts.finish {
        FinishMode::OpenPr => match &facts.pr {
            Some((PullRequestState::Merged, url)) => FinishPlan::PrExists {
                url: url.clone(),
                merged: true,
            },
            Some((PullRequestState::Open, url)) => FinishPlan::PrExists {
                url: url.clone(),
                merged: false,
            },
            Some((PullRequestState::Closed, _)) | None if has_commits => FinishPlan::PushAndOpenPr,
            Some((PullRequestState::Closed, _)) | None => no_commits(),
        },
        FinishMode::MergeIntoBase => {
            if !has_commits {
                no_commits()
            } else if facts.report.result.is_none() {
                FinishPlan::Fail(String::from("The agent did not report a result."))
            } else if !facts.report.checks_passed {
                FinishPlan::Fail(String::from("The project's checks did not pass."))
            } else {
                FinishPlan::MergeIntoBase
            }
        }
    }
}

/// Whether the issue branch is deleted on the remote once the issue ended.
///
/// Only after a successful merge into the base branch with the setting on. A PR keeps its
/// branch, and a failed run keeps it so a retry can continue from its commits.
pub const fn deletes_remote_branch(
    mode: FinishMode,
    merged: bool,
    setting: MergedRemoteBranch,
) -> bool {
    merged
        && matches!(mode, FinishMode::MergeIntoBase)
        && matches!(setting, MergedRemoteBranch::Delete)
}

/// `true` when deleting a remote branch failed only because it is not on the remote (the agent
/// never pushed it, or someone deleted it first): nothing is left to clean up.
pub fn remote_branch_already_gone(error: &str) -> bool {
    error.contains("remote ref does not exist")
}

#[cfg(test)]
mod tests;
