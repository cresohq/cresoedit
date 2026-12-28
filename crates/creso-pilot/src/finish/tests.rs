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
