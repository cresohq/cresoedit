use std::time::{Duration, SystemTime};

use super::*;

fn epoch(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

fn task(id: &str, state: BackgroundTaskState) -> BackgroundTask {
    BackgroundTask {
        id: id.to_owned(),
        name: String::from("sleep 60"),
        kind: String::from("shell"),
        description: String::from("sleep 60"),
        can_stop: true,
        state,
        output_file: None,
    }
}

#[test]
fn running_task_keeps_the_process_until_it_ends() {
    let mut work = BackgroundWork::default();
    let now = epoch(1_000);
    assert!(!work.keeps_alive(now));

    assert!(work.apply_task(task("t1", BackgroundTaskState::Running)));
    assert!(work.keeps_alive(now));
    assert!(!work.apply_task(task("t1", BackgroundTaskState::Running)));
    assert!(work.apply_task(task("t1", BackgroundTaskState::Paused)));
    assert!(work.keeps_alive(now));

    assert!(work.apply_task(task("t1", BackgroundTaskState::Completed)));
    assert!(!work.keeps_alive(now));
    assert_eq!(work.tasks(), []);
}

#[test]
fn terminal_update_of_unknown_task_changes_nothing() {
    let mut work = BackgroundWork::default();
    assert!(!work.apply_task(task("ghost", BackgroundTaskState::Stopped)));
    assert!(work.is_empty());
}

#[test]
fn wakeup_is_pending_until_its_turn_or_cancel() {
    let mut work = BackgroundWork::default();
    let set_at = epoch(10_000);
    let wakeup = ScheduledWakeup::after(set_at, 1_244, String::from("check CI"));
    assert_eq!(wakeup.at, epoch(11_244));
    assert!(work.apply_wakeup(WakeupChange::Scheduled(wakeup)));
    assert!(work.keeps_alive(set_at));

    // A background task finishing does not fire the wake-up.
    let finished = AutonomousTurnCause::TaskFinished(String::from("done"));
    assert!(!work.turn_started(&finished, epoch(11_300)));
    assert!(work.keeps_alive(epoch(11_300)));

    assert!(work.turn_started(&AutonomousTurnCause::ScheduledWakeup, epoch(11_244)));
    assert!(!work.keeps_alive(epoch(11_244)));

    // The wake-up turn schedules the next one before its cause arrives: that one stays.
    let next = ScheduledWakeup::after(epoch(11_250), 60, String::from("next"));
    work.apply_wakeup(WakeupChange::Scheduled(next));
    assert!(!work.turn_started(&AutonomousTurnCause::ScheduledWakeup, epoch(11_250)));
    assert!(work.keeps_alive(epoch(11_250)));

    let again = ScheduledWakeup::after(set_at, 600, String::from("again"));
    work.apply_wakeup(WakeupChange::Scheduled(again));
    assert!(work.apply_wakeup(WakeupChange::Cancelled));
    assert!(!work.keeps_alive(set_at));
    assert!(!work.apply_wakeup(WakeupChange::Cancelled));
}

#[test]
fn unknown_cause_fires_only_a_due_wakeup() {
    let mut work = BackgroundWork::default();
    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup::after(
        epoch(0),
        600,
        String::new(),
    )));
    assert!(!work.turn_started(&AutonomousTurnCause::Unknown, epoch(100)));
    assert!(work.wakeup(epoch(100)).is_some());
    // Slightly early still counts: the CLI's clock started before ours.
    assert!(work.turn_started(&AutonomousTurnCause::Unknown, epoch(590)));
    assert!(work.wakeup(epoch(590)).is_none());
}

#[test]
fn delay_is_clamped_like_claude_code() {
    assert_eq!(
        ScheduledWakeup::after(epoch(0), 5, String::new()).at,
        epoch(60)
    );
    assert_eq!(
        ScheduledWakeup::after(epoch(0), 99_999, String::new()).at,
        epoch(3_600)
    );
}

#[test]
fn expired_wakeup_stops_keeping_the_process_alive() {
    let mut work = BackgroundWork::default();
    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup::after(
        epoch(0),
        60,
        String::new(),
    )));
    let due = epoch(60);
    assert!(work.keeps_alive(due + WAKEUP_GRACE - Duration::from_secs(1)));
    assert!(!work.keeps_alive(due + WAKEUP_GRACE));
    assert!(!work.is_empty());
    assert!(work.clear());
    assert!(work.is_empty());
}

#[test]
fn cause_is_read_from_the_adapter_description() {
    assert_eq!(
        AutonomousTurnCause::from_description(Some(
            "A scheduled wakeup fired (set for 2026-12-06T20:36:00.000Z)."
        )),
        AutonomousTurnCause::ScheduledWakeup
    );
    assert_eq!(
        AutonomousTurnCause::from_description(Some("A scheduled task fired.")),
        AutonomousTurnCause::ScheduledTask
    );
    assert_eq!(
        AutonomousTurnCause::from_description(Some("Claude Code started a turn without a prompt.")),
        AutonomousTurnCause::Unknown
    );
    assert_eq!(
        AutonomousTurnCause::from_description(None),
        AutonomousTurnCause::Unknown
    );
    let finished = AutonomousTurnCause::from_description(Some("Background command completed"));
    assert_eq!(
        finished.notice(),
        "Background task finished · Background command completed"
    );
    assert_eq!(
        AutonomousTurnCause::ScheduledWakeup.notice(),
        "Scheduled wake-up"
    );
}

#[test]
fn only_shell_tasks_with_a_file_have_followable_output() {
    let mut shell = task("b1", BackgroundTaskState::Running);
    assert_eq!(shell.followable_output(), None);
    shell.output_file = Some(std::path::PathBuf::from("/tmp/tasks/b1.output"));
    assert_eq!(
        shell.followable_output(),
        Some(std::path::Path::new("/tmp/tasks/b1.output"))
    );
    let monitor = BackgroundTask {
        kind: String::from("monitor"),
        ..shell
    };
    assert_eq!(monitor.followable_output(), None);
}

#[test]
fn label_names_type_and_command() {
    let labelled = |kind: &str, name: &str| BackgroundTask {
        kind: kind.to_owned(),
        name: name.to_owned(),
        description: name.to_owned(),
        ..task("t1", BackgroundTaskState::Running)
    };
    assert_eq!(labelled("shell", "sleep 60").label(), "Shell · sleep 60");
    assert_eq!(labelled("monitor", "").label(), "Monitor");
    assert_eq!(
        labelled("task", "Background task").label(),
        "Background task"
    );
    assert_eq!(labelled("workflow", "deploy").label(), "Workflow · deploy");
    assert_eq!(labelled("subagent", "review").label(), "Subagent · review");
}
