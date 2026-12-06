use std::time::{Duration, SystemTime};

use creso_agents::{BackgroundTask, BackgroundTaskState, ScheduledWakeup};
use jiff::tz::TimeZone;

use super::{task_label, wakeup_label};

fn task(kind: &str, name: &str) -> BackgroundTask {
    BackgroundTask {
        id: String::from("t1"),
        name: name.to_owned(),
        kind: kind.to_owned(),
        description: name.to_owned(),
        can_stop: true,
        state: BackgroundTaskState::Running,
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
