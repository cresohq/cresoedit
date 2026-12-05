//! Deciding how an issue ends once the agent's run is over.

use creso_github::PullRequestState;

use crate::{AgentReport, FinishMode, ReportedResult};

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
    /// Commits on the issue branch that are not on the base branch.
    pub commits_ahead: u64,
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
            Some((PullRequestState::Closed, _)) | None if facts.commits_ahead > 0 => {
                FinishPlan::PushAndOpenPr
            }
            Some((PullRequestState::Closed, _)) | None => {
                FinishPlan::Fail(String::from("No changes were committed."))
            }
        },
        FinishMode::MergeIntoBase => {
            if facts.commits_ahead == 0 {
                FinishPlan::Fail(String::from("No changes were committed."))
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

#[cfg(test)]
mod tests {
    use creso_github::PullRequestState;

    use super::{FinishFacts, FinishPlan, plan_finish};
    use crate::{AgentReport, FinishMode, ReportedResult};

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
            commits_ahead: 2,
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
        f.commits_ahead = 0;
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
}
