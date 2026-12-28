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

#[test]
fn user_cancel_ends_the_wakeup_and_tells_the_agent_once() {
    let mut work = BackgroundWork::default();
    let now = epoch(1_000);
    assert!(!work.cancel_wakeup(now));
    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup::after(
        now,
        600,
        String::from("check CI"),
    )));

    assert!(work.cancel_wakeup(now));
    assert!(work.wakeup(now).is_none());
    assert!(!work.keeps_alive(now));
    assert!(work.is_empty());
    assert!(!work.cancel_wakeup(now));

    // Parking the CLI keeps the note: the saved conversation still counts on the wake-up.
    work.clear();
    assert_eq!(work.cancelled_note(), Some(WAKEUP_CANCELLED_NOTE));
    assert_eq!(
        work.prompt_with_cancelled_note(String::from("go on")),
        format!("{WAKEUP_CANCELLED_NOTE}\n\ngo on")
    );
    work.forget_cancelled_note();
    assert_eq!(work.cancelled_note(), None);
    assert_eq!(
        work.prompt_with_cancelled_note(String::from("go on")),
        "go on"
    );
}

#[test]
fn an_expired_wakeup_cannot_be_cancelled() {
    let mut work = BackgroundWork::default();
    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup::after(
        epoch(0),
        60,
        String::new(),
    )));
    let late = epoch(60) + WAKEUP_GRACE;
    assert!(!work.cancel_wakeup(late));
    assert_eq!(work.cancelled_note(), None);
}

#[test]
fn cancelled_wakeup_that_fires_anyway_is_reported_once() {
    let mut work = BackgroundWork::default();
    work.apply_task(task("t1", BackgroundTaskState::Running));
    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup::after(
        epoch(0),
        600,
        String::new(),
    )));
    assert!(work.cancel_wakeup(epoch(10)));
    // The task still keeps the CLI alive, so its timer can still fire.
    assert!(work.keeps_alive(epoch(10)));

    let finished = AutonomousTurnCause::TaskFinished(String::from("done"));
    assert!(!work.cancelled_wakeup_fired(&finished, epoch(600)));
    assert!(!work.cancelled_wakeup_fired(&AutonomousTurnCause::ScheduledWakeup, epoch(100)));
    assert!(work.cancelled_wakeup_fired(&AutonomousTurnCause::ScheduledWakeup, epoch(600)));
    // The same turn naming its cause again, or a later one, is not stopped twice.
    assert!(!work.cancelled_wakeup_fired(&AutonomousTurnCause::ScheduledWakeup, epoch(601)));
    assert!(!work.cancelled_wakeup_fired(&AutonomousTurnCause::Unknown, epoch(900)));
    // The agent still hears about it with the next prompt.
    assert!(work.cancelled_note().is_some());
}

#[test]
fn agent_decision_about_its_wakeup_drops_the_cancel_note() {
    let mut work = BackgroundWork::default();
    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup::after(
        epoch(0),
        600,
        String::new(),
    )));
    assert!(work.cancel_wakeup(epoch(0)));
    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup::after(
        epoch(5),
        300,
        String::new(),
    )));
    assert_eq!(work.cancelled_note(), None);
    assert!(!work.cancelled_wakeup_fired(&AutonomousTurnCause::ScheduledWakeup, epoch(600)));
    assert!(work.wakeup(epoch(5)).is_some());
}

#[test]
fn telling_the_agent_keeps_stopping_a_wakeup_its_cli_can_still_fire() {
    let mut work = BackgroundWork::default();
    work.apply_task(task("t1", BackgroundTaskState::Running));
    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup::after(
        epoch(0),
        600,
        String::new(),
    )));
    assert!(work.cancel_wakeup(epoch(10)));
    work.forget_cancelled_note();
    assert_eq!(work.cancelled_note(), None);
    assert!(work.cancelled_wakeup_fired(&AutonomousTurnCause::ScheduledWakeup, epoch(600)));
    assert_eq!(
        work,
        BackgroundWork {
            tasks: work.tasks.clone(),
            subagents: Vec::new(),
            wakeup: None,
            cancelled: None,
        }
    );
}

#[test]
fn a_restored_note_is_told_but_stops_nothing() {
    assert_eq!(BackgroundWork::restored(None), BackgroundWork::default());
    let mut work = BackgroundWork::restored(Some(600));
    assert_eq!(work.cancelled_note_secs(), Some(600));
    assert!(work.cancelled_note().is_some());
    assert!(!work.cancelled_wakeup_fired(&AutonomousTurnCause::ScheduledWakeup, epoch(600)));
    work.forget_cancelled_note();
    assert_eq!(work, BackgroundWork::default());
}

#[test]
fn a_reported_subagent_keeps_the_process_until_it_ends() {
    let launch = |state, agent: Option<&str>| ToolCallInfo {
        call_id: String::from("launch"),
        subagent: Some(crate::SubagentInfo {
            state,
            agent: agent.map(str::to_owned),
            ..crate::SubagentInfo::default()
        }),
        ..ToolCallInfo::default()
    };
    let running = Some(SubagentState::Running);
    let mut work = BackgroundWork::default();
    // A foreground launch, and a run CresoEdit tracks itself.
    work.observe_subagent(&launch(None, None));
    work.observe_subagent(&launch(running, Some("codex")));
    assert!(!work.is_running());

    work.observe_subagent(&launch(running, None));
    work.observe_subagent(&launch(running, None));
    // An update that says nothing about the state.
    work.observe_subagent(&launch(None, None));
    assert!(work.keeps_alive(epoch(0)));
    work.observe_subagent(&launch(Some(SubagentState::Completed), None));
    assert!(!work.keeps_alive(epoch(0)));

    work.observe_subagent(&launch(running, None));
    assert!(work.clear());
    assert!(!work.is_running());
}
