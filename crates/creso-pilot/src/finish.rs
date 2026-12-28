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
mod tests {
    use creso_github::PullRequestState;

    use super::{
        FinishFacts, FinishPlan, deletes_remote_branch, plan_finish, remote_branch_already_gone,
    };
    use crate::{AgentReport, FinishMode, MergedRemoteBranch, ReportedResult};

    fn facts(result: Option<ReportedResult>, finish: FinishMode) -> FinishFacts {
        FinishFacts {
            report: AgentReport {
                result,
                checks_passed: true,
                manual_test: None,
            },
            blocked_label: false,
            finish,
            pr: None,
            commits_ahead: Ok(2),
        }
    }

    #[test]
    fn blocked_wins_over_everything() {
        let mut f = facts(Some(ReportedResult::Done), FinishMode::MergeIntoBase);
        f.blocked_label = true;
        assert_eq!(plan_finish(&f), FinishPlan::Blocked);
        assert_eq!(
            plan_finish(&facts(Some(ReportedResult::Blocked), FinishMode::OpenPr)),
            FinishPlan::Blocked
        );
    }

    /// "No changes were committed" would blame the agent for a Git command that failed.
    #[test]
    fn unknown_commits_are_not_reported_as_missing() {
        for mode in [FinishMode::OpenPr, FinishMode::MergeIntoBase] {
            let mut f = facts(Some(ReportedResult::Done), mode);
            f.commits_ahead = Err(String::from("not a git repository"));
            let reason = "Could not check the agent's commits: not a git repository";
            assert_eq!(plan_finish(&f), FinishPlan::Fail(String::from(reason)));
        }
    }

    #[test]
    fn pr_mode_uses_the_agents_pr_or_opens_one() {
        let mut f = facts(None, FinishMode::OpenPr);
        f.pr = Some((PullRequestState::Open, String::from("u")));
        assert_eq!(
            plan_finish(&f),
            FinishPlan::PrExists {
                url: String::from("u"),
                merged: false
            }
        );
        f.pr = None;
        assert_eq!(plan_finish(&f), FinishPlan::PushAndOpenPr);
        f.commits_ahead = Ok(0);
        assert!(matches!(plan_finish(&f), FinishPlan::Fail(_)));
    }

    #[test]
    fn merge_mode_needs_commits_a_report_and_passing_checks() {
        let ok = facts(Some(ReportedResult::Done), FinishMode::MergeIntoBase);
        assert_eq!(plan_finish(&ok), FinishPlan::MergeIntoBase);
        let mut failing = ok;
        failing.report.checks_passed = false;
        assert!(matches!(plan_finish(&failing), FinishPlan::Fail(r) if r.contains("checks")));
        let silent = facts(None, FinishMode::MergeIntoBase);
        assert!(matches!(plan_finish(&silent), FinishPlan::Fail(r) if r.contains("report")));
        assert!(matches!(
            plan_finish(&facts(Some(ReportedResult::Failed), FinishMode::OpenPr)),
            FinishPlan::Fail(_)
        ));
    }

    #[test]
    fn remote_branch_is_deleted_only_after_a_merge_with_the_setting_on() {
        let (delete, keep) = (MergedRemoteBranch::Delete, MergedRemoteBranch::Keep);
        assert!(deletes_remote_branch(
            FinishMode::MergeIntoBase,
            true,
            delete
        ));
        assert!(!deletes_remote_branch(
            FinishMode::MergeIntoBase,
            true,
            keep
        ));
        assert!(!deletes_remote_branch(
            FinishMode::MergeIntoBase,
            false,
            delete
        ));
        assert!(!deletes_remote_branch(FinishMode::OpenPr, true, delete));
    }

    #[test]
    fn missing_remote_branch_is_not_a_failure() {
        assert!(remote_branch_already_gone(
            "git push failed: error: unable to delete 'pilot/1-x': remote ref does not exist"
        ));
        assert!(!remote_branch_already_gone(
            "Could not resolve host: github.com"
        ));
    }
}
