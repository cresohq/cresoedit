//! Regression tests for #619: issues a crash left behind go back to the queue, others stay.

use creso_github::{IssueState, IssueSummary};
use creso_pilot::{
    ActiveRun, LEFT_BEHIND_REASON, PilotStore, QueueEntry, ResumePoint, ReturnPlan, WORKING_LABEL,
};

use super::{LeftBehind, refusal};
use crate::pilot::project::CurrentRun;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn issue(number: u64) -> IssueSummary {
    IssueSummary {
        number,
        title: format!("Issue {number}"),
        body: String::new(),
        labels: Vec::new(),
        created_at: String::new(),
        url: String::new(),
        state: IssueState::Open,
    }
}

fn current(number: u64, chat: Option<&str>) -> CurrentRun {
    CurrentRun {
        started_at: 10,
        chat_id: chat.map(ToOwned::to_owned),
        ..CurrentRun::new(issue(number), 1, Vec::new())
    }
}

fn left(issue: u64) -> ActiveRun {
    ActiveRun {
        issue,
        title: String::new(),
        url: String::new(),
        started_at: 10,
        labeling: Some(String::from("LE_ours")),
        resume: None,
    }
}

#[test]
fn runs_are_recorded_only_when_they_change() -> TestResult {
    let temp = tempfile::tempdir()?;
    let store = PilotStore::in_base(temp.path(), std::path::Path::new("/p"));
    let mut state = LeftBehind::new(&store);
    assert!(
        state.next_record(std::iter::empty()).is_none(),
        "idle costs nothing"
    );

    let preparing = [current(7, None)];
    let first = state.next_record(preparing.iter()).ok_or("not recorded")?;
    assert_eq!(first.runs.first().map(|run| run.resume.clone()), Some(None));
    assert!(state.next_record(preparing.iter()).is_none());

    // The agent works now: its chat is where the issue continues.
    let working = [current(7, Some("chat-7"))];
    let second = state.next_record(working.iter()).ok_or("not recorded")?;
    assert!(second.version > first.version);
    let resume = second.runs.first().and_then(|run| run.resume.clone());
    assert_eq!(
        resume,
        Some(ResumePoint {
            chat_id: Some(String::from("chat-7")),
            reason: String::from(LEFT_BEHIND_REASON),
        })
    );

    let ended = state
        .next_record(std::iter::empty())
        .ok_or("not recorded")?;
    assert_eq!(ended.runs.len(), 0);
    assert!(state.next_record(std::iter::empty()).is_none());
    Ok(())
}

#[test]
fn an_issue_labeled_for_pickup_again_is_no_longer_offered() -> TestResult {
    let temp = tempfile::tempdir()?;
    let store = PilotStore::in_base(temp.path(), std::path::Path::new("/p"));
    let mut state = LeftBehind::new(&store);
    state.issues = vec![left(7), left(8)];
    let queue = [QueueEntry {
        issue: issue(8),
        waiting_on: Vec::new(),
        needs: None,
    }];
    assert_eq!(state.take_queued(&queue), [left(8)]);
    assert_eq!(state.issues, [left(7)]);
    Ok(())
}

#[test]
fn only_a_requeued_issue_has_nothing_to_explain() {
    assert_eq!(refusal(ReturnPlan::Requeue, 7, "agent:ready"), None);
    for plan in [
        ReturnPlan::Settled,
        ReturnPlan::TakenOver,
        ReturnPlan::Unknown,
    ] {
        let text = refusal(plan, 7, "agent:ready").unwrap_or_default();
        assert!(text.contains("#7") && text.contains(WORKING_LABEL));
        assert!(text.contains("labels were left alone"), "{text}");
    }
}

/// Runs [`super::give_back`] against a stand-in for `gh` that logs its calls.
#[cfg(unix)]
mod with_gh {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use creso_github::GhCli;
    use creso_pilot::{PilotStore, ReturnPlan, RunJournal};

    use super::super::give_back;
    use super::{TestResult, left};
    use crate::pilot::prepare::record_labeling;

    fn fake_gh(dir: &Path, label: &str, event: &str) -> Result<GhCli, Box<dyn std::error::Error>> {
        let binary = dir.join("gh");
        let log = dir.join("log");
        let script = format!(
            r#"#!/bin/sh
echo "$*" | head -1 >> '{}'
case "$1 $2" in
"issue view") echo '{{"number":7,"state":"OPEN","labels":[{{"name":"{label}"}}]}}' ;;
"api graphql") echo '{{"data":{{"repository":{{"issue":{{"timelineItems":{{"nodes":[{{"__typename":"LabeledEvent","id":"{event}","label":{{"name":"agent:working"}}}}]}}}}}}}}}}' ;;
esac
"#,
            log.display()
        );
        // Written under another name: a file still open for writing cannot be started.
        let draft = dir.join("gh.draft");
        fs::write(&draft, script)?;
        fs::set_permissions(&draft, fs::Permissions::from_mode(0o755))?;
        fs::rename(&draft, &binary)?;
        Ok(GhCli::new(binary, Some(dir.to_path_buf())))
    }

    fn edits(dir: &Path) -> Result<Vec<String>, std::io::Error> {
        Ok(fs::read_to_string(dir.join("log"))?
            .lines()
            .filter(|line| !line.starts_with("issue view") && !line.starts_with("api graphql"))
            .map(ToOwned::to_owned)
            .collect())
    }

    #[test]
    fn our_label_is_replaced_with_the_pickup_label() -> TestResult {
        let temp = tempfile::tempdir()?;
        let gh = fake_gh(temp.path(), "agent:working", "LE_ours")?;
        let plan = give_back(&gh, &left(7), "agent:ready")?;
        assert_eq!(plan, ReturnPlan::Requeue);
        assert_eq!(
            edits(temp.path())?,
            [
                "label create agent:ready",
                "issue edit 7 --add-label agent:ready --remove-label agent:working",
            ]
        );
        Ok(())
    }

    #[test]
    fn an_issue_someone_else_took_is_not_changed() -> TestResult {
        let temp = tempfile::tempdir()?;
        let gh = fake_gh(temp.path(), "agent:working", "LE_theirs")?;
        let plan = give_back(&gh, &left(7), "agent:ready")?;
        assert_eq!(plan, ReturnPlan::TakenOver);
        assert_eq!(edits(temp.path())?.len(), 0);

        let settled = tempfile::tempdir()?;
        let gh = fake_gh(settled.path(), "agent:blocked", "LE_ours")?;
        let plan = give_back(&gh, &left(7), "agent:ready")?;
        assert_eq!(plan, ReturnPlan::Settled);
        assert_eq!(edits(settled.path())?.len(), 0);
        Ok(())
    }

    #[test]
    fn a_run_records_who_labeled_its_issue() -> TestResult {
        let temp = tempfile::tempdir()?;
        let gh = fake_gh(temp.path(), "agent:working", "LE_new")?;
        let store = PilotStore::in_base(temp.path(), Path::new("/p"));
        let journal = RunJournal::new(&store);
        journal.save(1, vec![left(7)])?;
        record_labeling(&gh, &journal, 7, "");
        let mut records = Vec::new();
        for entry in fs::read_dir(store.dir().join("active-runs"))? {
            records.push(fs::read_to_string(entry?.path())?);
        }
        assert!(records.concat().contains("LE_new"), "{records:?}");
        Ok(())
    }
}
