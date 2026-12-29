//! The timer of planned messages.

use std::time::{Duration, SystemTime};

use crate::context::Cx;

use super::AgentRegistry;

/// Longest single sleep: the clock may be set, and timers can stand still while the computer
/// sleeps.
const LONGEST: Duration = Duration::from_secs(60);
/// A message that is due but cannot be sent yet, such as while a chat rewinds, is tried again.
const DUE_AGAIN: Duration = Duration::from_secs(1);

impl AgentRegistry {
    /// Sleeps until the next planned message is due, if there is one. They are sent while the
    /// program runs, also when no window shows the workspace. Call it after planning one.
    pub fn ensure_timer_running(cx: &mut Cx<'_>) {
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        let Some(next) = registry.next_planned() else {
            if registry.timer_task.is_some() {
                cx.update_global::<Self, _>(|registry, _| registry.timer_task = None);
            }
            return;
        };
        let pause = pause(next, cx.time());
        let task = cx.spawn(async move |cx| {
            cx.background_executor().timer(pause).await;
            cx.update(|cx| {
                Self::drain_due_scheduled_prompts(cx);
                Self::ensure_timer_running(cx);
            });
        });
        cx.update_global::<Self, _>(|registry, _| registry.timer_task = Some(task));
    }

    /// Whether a planned message wakes the program up.
    #[must_use]
    pub const fn has_timer(&self) -> bool {
        self.timer_task.is_some()
    }

    fn next_planned(&self) -> Option<SystemTime> {
        // Both start the timer again when they are over.
        let present = self.workspaces.values();
        let present = present.filter(|runtime| runtime.root_dir_exists);
        let chats = present.flat_map(|runtime| &runtime.sessions);
        chats
            .filter(|chat| !chat.queue_paused)
            .filter_map(|chat| chat.scheduled_prompts.next_send_at())
            .min()
    }
}

fn pause(next: SystemTime, now: SystemTime) -> Duration {
    let left = next.duration_since(now).unwrap_or_default();
    left.clamp(DUE_AGAIN, LONGEST)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::pause;

    #[test]
    fn it_sleeps_until_a_message_is_due() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_hours(1);
        for (next, expected) in [
            (now + Duration::from_secs(20), 20),
            (now + Duration::from_hours(5), 60),
            (now, 1),
            (now - Duration::from_mins(5), 1),
        ] {
            assert_eq!(pause(next, now), Duration::from_secs(expected), "{next:?}");
        }
    }
}
