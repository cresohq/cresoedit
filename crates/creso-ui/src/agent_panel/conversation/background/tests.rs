use std::time::{Duration, SystemTime};

use creso_agents::{
    BackgroundTask, BackgroundTaskState, BackgroundWork, ScheduledWakeup, WakeupChange,
};
use jiff::tz::TimeZone;

use super::{background_status_label, task_label, wakeup_label};

fn task(kind: &str, name: &str) -> BackgroundTask {
    BackgroundTask {
        id: String::from("t1"),
        name: name.to_owned(),
        kind: kind.to_owned(),
        description: name.to_owned(),
        can_stop: true,
        state: BackgroundTaskState::Running,
        output_file: None,
    }
}

#[test]
fn wakeup_shows_the_absolute_time_and_reason() {
    let at = SystemTime::UNIX_EPOCH + Duration::from_mins(21 * 60 + 36);
    let wakeup = ScheduledWakeup {
        at,
        reason: String::from(" check CI "),
    };
    assert_eq!(
        wakeup_label(&wakeup, &TimeZone::UTC),
        "Wakes up at 21:36 · check CI"
    );
    let silent = ScheduledWakeup {
        at,
        reason: String::new(),
    };
    assert_eq!(wakeup_label(&silent, &TimeZone::UTC), "Wakes up at 21:36");
}

#[test]
fn task_label_names_type_and_command() {
    assert_eq!(task_label(&task("shell", "sleep 60")), "Shell · sleep 60");
    assert_eq!(task_label(&task("monitor", "")), "Monitor");
    assert_eq!(
        task_label(&task("task", "Background task")),
        "Background task"
    );
    assert_eq!(task_label(&task("workflow", "deploy")), "Workflow · deploy");
}

#[test]
fn status_replaces_ready_while_work_is_pending() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_hours(21);
    let mut work = BackgroundWork::default();
    assert_eq!(background_status_label(&work, now, &TimeZone::UTC), None);

    work.apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
        at: now + Duration::from_mins(36),
        reason: String::from("check CI"),
    }));
    assert_eq!(
        background_status_label(&work, now, &TimeZone::UTC).as_deref(),
        Some("Waiting · wakes 21:36")
    );

    work.apply_task(task("shell", "sleep 60"));
    assert_eq!(
        background_status_label(&work, now, &TimeZone::UTC).as_deref(),
        Some("Background · 1 task · wakes 21:36")
    );

    let mut second = task("monitor", "tail log");
    second.id = String::from("t2");
    work.apply_task(second);
    work.apply_wakeup(WakeupChange::Cancelled);
    assert_eq!(
        background_status_label(&work, now, &TimeZone::UTC).as_deref(),
        Some("Background · 2 tasks")
    );
}
