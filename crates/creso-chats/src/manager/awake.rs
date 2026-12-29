//! Keeps the computer awake while agents work or phones are served, as set. Creso Pilot and
//! routines keep it awake in the editor, which runs them.

use std::cell::{Cell, RefCell};
use std::time::{Duration, SystemTime};

use creso_chats_client::project::AgentWork;
use creso_core::keep_awake::{KeepAwakeMode, SleepBlocker};
use tokio::task::JoinHandle;
use tracing::warn;

/// Longest wait before the end of a wake-up is compared with the clock again. Timers do not count
/// time while the computer sleeps, so an end that passed meanwhile is noticed within this time.
const MAX_WAIT: Duration = Duration::from_mins(10);

#[derive(Default)]
pub(super) struct Awake {
    /// Present while there is a reason to stay awake.
    blocker: RefCell<Option<SleepBlocker>>,
    failed: Cell<bool>,
    /// Looks again when the wake-up an agent waits for has passed: nothing else says so.
    end: RefCell<Option<(SystemTime, JoinHandle<()>)>>,
}

impl Awake {
    pub(super) fn follow(&self, mode: KeepAwakeMode, work: AgentWork, serving: bool) {
        let awake = mode.keeps_awake(work != AgentWork::None, serving);
        let mut blocker = self.blocker.borrow_mut();
        if !awake {
            *blocker = None;
            self.failed.set(false);
        } else if blocker.is_none() && !self.failed.get() {
            *blocker = SleepBlocker::start()
                .inspect_err(|err| warn!(%err, "Could not start keeping the computer awake"))
                .ok();
            self.failed.set(blocker.is_none());
        }
    }

    /// Calls `look` when `work` ends by itself.
    pub(super) fn look_at_end(&self, work: AgentWork, now: SystemTime, look: impl Fn() + 'static) {
        let end = match work {
            AgentWork::Until(end) => Some(end),
            AgentWork::None | AgentWork::Running => None,
        };
        let mut armed = self.end.borrow_mut();
        if let Some((at, timer)) = &*armed {
            if Some(*at) == end && !timer.is_finished() {
                return;
            }
            timer.abort();
        }
        *armed = end.map(|end| {
            let wait = end.duration_since(now).unwrap_or_default().min(MAX_WAIT);
            let timer = tokio::task::spawn_local(async move {
                tokio::time::sleep(wait).await;
                look();
            });
            (end, timer)
        });
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use tokio::runtime::Builder;
    use tokio::task::LocalSet;

    use super::*;

    #[test]
    fn work_and_phones_keep_it_awake_as_set() {
        use KeepAwakeMode::{Agents, AgentsAndRemote, Off};
        let awake = Awake::default();
        let cases = [
            (Agents, AgentWork::Running, false, true),
            (Agents, AgentWork::None, true, false),
            (AgentsAndRemote, AgentWork::None, true, true),
            (Off, AgentWork::Running, true, false),
            (
                AgentsAndRemote,
                AgentWork::Until(SystemTime::now()),
                false,
                true,
            ),
            (AgentsAndRemote, AgentWork::None, false, false),
        ];
        for (mode, work, serving, expected) in cases {
            awake.follow(mode, work, serving);
            let holds = awake.blocker.borrow().is_some();
            assert_eq!(holds, expected, "{mode:?}, {work:?}, serving: {serving}");
        }
    }

    #[test]
    fn a_wakeup_that_nobody_reports_ends_by_itself() -> std::io::Result<()> {
        let runtime = Builder::new_current_thread().enable_time().build()?;
        let looks = Rc::new(Cell::new(0));
        let now = SystemTime::now();
        let soon = AgentWork::Until(now + Duration::from_millis(20));
        LocalSet::new().block_on(&runtime, async {
            let awake = Awake::default();
            let look = |work| {
                let looks = Rc::clone(&looks);
                awake.look_at_end(work, now, move || looks.set(looks.get() + 1));
            };
            look(soon);
            look(soon);
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(looks.get(), 1, "once, however often it was looked at");
            look(soon);
            look(AgentWork::Running);
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(looks.get(), 1, "the agent works again");
        });
        Ok(())
    }
}
