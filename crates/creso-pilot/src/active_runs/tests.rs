use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::PoisonError;
use std::thread;
use std::time::{Duration, Instant};

use creso_github::{IssueState, IssueSummary};
use tempfile::{TempDir, tempdir};

use super::{ActiveRun, RECORDS_DIR, ReturnPlan, RunJournal, ended, plan_return};
use crate::{ArchiveOp, IssueResult, PilotStore, ResultKind, ResumePoint, WORKING_LABEL};

/// No issue.
const NONE: [u64; 0] = [];

type TestResult = Result<(), Box<dyn Error>>;

fn store() -> Result<(TempDir, PilotStore), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/p"));
    Ok((temp, store))
}

fn run(issue: u64, started_at: u64) -> ActiveRun {
    ActiveRun {
        issue,
        title: format!("Issue {issue}"),
        url: format!("https://github.com/o/r/issues/{issue}"),
        started_at,
        labeling: None,
        resume: Some(ResumePoint {
            chat_id: Some(format!("chat-{issue}")),
            reason: String::from("ended"),
        }),
    }
}

fn result(issue: u64, finished_at: u64) -> IssueResult {
    IssueResult {
        issue,
        title: String::new(),
        kind: ResultKind::PrOpen,
        url: None,
        detail: String::new(),
        provider: None,
        finished_at,
        chat_id: None,
    }
}

fn numbers(runs: &[ActiveRun]) -> Vec<u64> {
    runs.iter().map(|run| run.issue).collect()
}

/// Ends the journal's process: dropping it releases the lock, as the system does.
///
/// Waits until the lock is free: a process another test starts at this moment shares the open
/// file until it runs its program.
fn end(journal: RunJournal) -> TestResult {
    let state = journal
        .state
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    let Some(owner) = state.owner else {
        return Ok(());
    };
    let record = owner.record.clone();
    drop(owner);
    let deadline = Instant::now() + Duration::from_secs(20);
    while ended(&record).is_none() {
        if Instant::now() > deadline {
            return Err("the lock of an ended process was not released".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

fn record_files(store: &PilotStore) -> usize {
    fs::read_dir(store.dir().join(RECORDS_DIR)).map_or(0, Iterator::count)
}

#[test]
fn runs_are_left_behind_only_once_their_process_ended() -> TestResult {
    let (_temp, store) = store()?;
    let journal = RunJournal::new(&store);
    journal.save(1, vec![run(8, 20), run(7, 10)])?;
    journal.set_labeling(7, String::from("LE_7"))?;
    // The process still lives: nothing is offered or changed.
    assert_eq!(numbers(&store.load_left_behind()?), NONE);
    store.forget_left_behind(7)?;
    end(journal)?;
    let left = store.load_left_behind()?;
    assert_eq!(numbers(&left), [7, 8]);
    let labelings: Vec<_> = left.iter().map(|run| run.labeling.as_deref()).collect();
    assert_eq!(labelings, [Some("LE_7"), None]);
    assert_eq!(
        left.first().and_then(|r| r.resume.clone()),
        run(7, 10).resume
    );
    Ok(())
}

#[test]
fn ended_runs_leave_nothing_behind() -> TestResult {
    let (_temp, store) = store()?;
    let journal = RunJournal::new(&store);
    // Nothing on disk before the first run.
    journal.save(1, Vec::new())?;
    assert_eq!(record_files(&store), 0);
    journal.save(2, vec![run(7, 10)])?;
    journal.save(3, Vec::new())?;
    end(journal)?;
    assert_eq!(numbers(&store.load_left_behind()?), NONE);
    assert_eq!(record_files(&store), 0, "the empty record is cleaned up");
    Ok(())
}

#[test]
fn an_older_snapshot_never_replaces_a_newer_one() -> TestResult {
    let (_temp, store) = store()?;
    let journal = RunJournal::new(&store);
    journal.save(2, vec![run(8, 20)])?;
    journal.save(1, vec![run(7, 10)])?;
    journal.set_labeling(7, String::from("late"))?;
    end(journal)?;
    assert_eq!(numbers(&store.load_left_behind()?), [8]);
    Ok(())
}

#[test]
fn a_new_run_of_an_issue_does_not_inherit_the_old_labeling() -> TestResult {
    let (_temp, store) = store()?;
    let journal = RunJournal::new(&store);
    journal.save(1, vec![run(7, 10)])?;
    journal.set_labeling(7, String::from("LE_old"))?;
    journal.save(2, vec![run(7, 10), run(8, 20)])?;
    journal.save(3, vec![run(8, 20)])?;
    journal.save(4, vec![run(7, 30), run(8, 20)])?;
    end(journal)?;
    let left = store.load_left_behind()?;
    assert!(left.iter().all(|run| run.labeling.is_none()));
    Ok(())
}

#[test]
fn records_of_several_crashes_are_merged_and_forgotten_together() -> TestResult {
    let (_temp, store) = store()?;
    let first = RunJournal::new(&store);
    first.save(1, vec![run(7, 10), run(8, 11)])?;
    let second = RunJournal::new(&store);
    second.save(1, vec![run(7, 50)])?;
    let alive = RunJournal::new(&store);
    alive.save(1, vec![run(9, 60)])?;
    end(first)?;
    end(second)?;
    let left = store.load_left_behind()?;
    assert_eq!(numbers(&left), [8, 7]);
    assert_eq!(left.last().map(|run| run.started_at), Some(50));
    store.forget_left_behind(7)?;
    assert_eq!(numbers(&store.load_left_behind()?), [8]);
    end(alive)?;
    assert_eq!(numbers(&store.load_left_behind()?), [8, 9]);
    Ok(())
}

#[test]
fn finished_issues_are_not_left_behind() -> TestResult {
    let (_temp, store) = store()?;
    let journal = RunJournal::new(&store);
    journal.save(1, vec![run(7, 100), run(8, 100), run(9, 100)])?;
    end(journal)?;
    store.append_result(result(7, 150))?;
    store.update_archive(&ArchiveOp::Archive(store.load_results()?))?;
    // The result of an earlier run of the same issue does not count.
    store.append_result(result(8, 50))?;
    store.append_result(result(9, 100))?;
    assert_eq!(numbers(&store.load_left_behind()?), [8]);
    Ok(())
}

#[test]
fn a_broken_record_does_not_hide_the_others() -> TestResult {
    let (_temp, store) = store()?;
    let journal = RunJournal::new(&store);
    journal.save(1, vec![run(7, 10)])?;
    end(journal)?;
    fs::write(store.dir().join(RECORDS_DIR).join("1-1.json"), "{oops")?;
    assert_eq!(numbers(&store.load_left_behind()?), [7]);
    Ok(())
}

#[test]
fn only_an_issue_still_labeled_by_the_run_is_put_back() {
    let issue = |labels: &[&str], state| IssueSummary {
        number: 7,
        title: String::new(),
        body: String::new(),
        labels: labels.iter().map(|label| (*label).to_owned()).collect(),
        created_at: String::new(),
        url: String::new(),
        state,
    };
    let ours = ActiveRun {
        labeling: Some(String::from("LE_1")),
        ..run(7, 10)
    };
    let working = issue(&[WORKING_LABEL], IssueState::Open);
    assert_eq!(
        plan_return(&ours, &working, Some("LE_1")),
        ReturnPlan::Requeue
    );
    // Labeled again by another machine or a chat.
    assert_eq!(
        plan_return(&ours, &working, Some("LE_2")),
        ReturnPlan::TakenOver
    );
    assert_eq!(plan_return(&ours, &working, None), ReturnPlan::Unknown);
    assert_eq!(
        plan_return(&run(7, 10), &working, Some("LE_1")),
        ReturnPlan::Unknown
    );
    let blocked = issue(&["agent:blocked"], IssueState::Open);
    assert_eq!(plan_return(&ours, &blocked, None), ReturnPlan::Settled);
    let closed = issue(&[WORKING_LABEL], IssueState::Closed);
    assert_eq!(
        plan_return(&ours, &closed, Some("LE_1")),
        ReturnPlan::Settled
    );
}
