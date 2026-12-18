use creso_github::{IssueState, IssueSummary};
use creso_pilot::{FleetMode, QueueEntry, RunStep, StopWait};
use creso_ui_shared::view_helpers::Tone;

use super::{
    PlayButton, can_stop_run, header_controls, idle_text, indicator_label, queue_without_runs,
};

fn entry(number: u64) -> QueueEntry {
    QueueEntry {
        issue: IssueSummary {
            number,
            title: format!("Issue {number}"),
            body: String::new(),
            labels: Vec::new(),
            created_at: String::new(),
            url: String::new(),
            state: IssueState::Open,
        },
        waiting_on: Vec::new(),
        needs: None,
    }
}

#[test]
fn retries_go_first_and_running_issues_are_left_out() {
    let queue = vec![entry(1), entry(2), entry(3), entry(4)];
    let shown = queue_without_runs(queue, |n| n == 3, |n| n == 2);
    let numbers: Vec<u64> = shown.iter().map(|e| e.issue.number).collect();
    assert_eq!(numbers, [3, 1, 4]);
}

#[test]
fn header_buttons_follow_the_mode_and_the_runs() {
    let idle = header_controls(FleetMode::Idle, &[]);
    assert_eq!(idle.play, Some(PlayButton::Play));
    assert!(!idle.can_pause && !idle.can_stop);
    assert_eq!(idle.tone, Tone::Neutral);

    let running = header_controls(FleetMode::Running, &[RunStep::Working, RunStep::Waiting]);
    // One run waits: Play retries it now while the other keeps working.
    assert_eq!(running.play, Some(PlayButton::RetryNow));
    assert!(running.can_pause && running.can_stop);
    assert_eq!(running.tone, Tone::Success);

    let all_waiting = header_controls(FleetMode::Running, &[RunStep::Waiting]);
    assert_eq!(all_waiting.tone, Tone::Warning);

    let busy = header_controls(FleetMode::Running, &[RunStep::Finishing]);
    assert_eq!(busy.play, None);
    assert!(busy.can_pause);

    // Paused while an issue still finishes: Play resumes, Stop stops the running issue.
    let pausing = header_controls(FleetMode::Paused, &[RunStep::Working]);
    assert_eq!(pausing.play, Some(PlayButton::Play));
    assert!(!pausing.can_pause && pausing.can_stop);

    let stopping = header_controls(FleetMode::Stopping, &[RunStep::Stopping(StopWait::Abort)]);
    assert_eq!(stopping.play, None);
    assert!(!stopping.can_pause && stopping.can_stop);
    assert_eq!(stopping.tone, Tone::Warning);
}

#[test]
fn a_run_can_be_stopped_until_it_stops_or_fails() {
    assert!(can_stop_run(RunStep::Preparing));
    assert!(can_stop_run(RunStep::AwaitingFinish));
    assert!(can_stop_run(RunStep::Finishing));
    assert!(!can_stop_run(RunStep::Failing));
    assert!(!can_stop_run(RunStep::Stopping(StopWait::Finish)));
}

#[test]
fn the_indicator_names_one_issue_or_counts_several() {
    assert_eq!(indicator_label("Paused", 0, None), "Creso Pilot · Paused");
    assert_eq!(
        indicator_label("Running", 1, Some(12)),
        "Creso Pilot · #12 · Running"
    );
    assert_eq!(
        indicator_label("Running", 3, Some(12)),
        "Creso Pilot · 3 running · Running"
    );
}

#[test]
fn idle_text_explains_the_mode() {
    assert_eq!(
        idle_text(FleetMode::Running, true),
        "Picking the next issue…"
    );
    assert!(idle_text(FleetMode::Idle, false).starts_with("Not running"));
}
