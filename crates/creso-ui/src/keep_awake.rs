//! Keeps the computer awake while there is a reason to (Settings → Application → Keep computer
//! awake).
//!
//! Follows changes that are announced anyway: the agent registry, the Pilot and routine runners,
//! and the Companion's start and stop. Nothing is followed with the setting off, or while the
//! Companion alone keeps the computer awake.

use std::time::{Duration, SystemTime};

use creso_core::keep_awake::{KeepAwakeMode, SleepBlocker};
use creso_kit::{App, BorrowAppContext, Global, Subscription, Task};
use creso_ui_agents::editor::{AppChats as _, Shared};
use creso_ui_pilot::activity;
use tracing::warn;

use crate::agent_registry::{AgentRegistry, AgentWork};

/// Longest wait before a wake-up's end is compared with the clock again. Timers do not count time
/// while the computer sleeps, so an end that passed meanwhile is noticed within this interval.
const MAX_WAIT: Duration = Duration::from_mins(10);

/// App-wide state of the setting. Quitting needs no cleanup: the block ends with the process.
#[derive(Default)]
pub(crate) struct KeepAwake {
    mode: KeepAwakeMode,
    /// Whether this process serves the Companion (not one that stands by for another).
    companion_serving: bool,
    /// Present while there is a reason to stay awake.
    blocker: Option<SleepBlocker>,
    /// Present while work decides about staying awake.
    work: Option<WorkFollower>,
}

impl Global for KeepAwake {}

struct WorkFollower {
    _subscriptions: Vec<Subscription>,
    /// Looks again when the last wake-up an agent waits for has passed.
    wakeup_end: Option<(SystemTime, Task<()>)>,
}

impl KeepAwake {
    /// Starts to follow the reasons to stay awake with the setting `mode`.
    pub(crate) fn init(mode: KeepAwakeMode, cx: &mut App) {
        cx.set_global(Self {
            mode,
            ..Self::default()
        });
        cx.defer(Self::refresh);
    }

    /// Applies the setting.
    pub(crate) fn apply_setting(mode: KeepAwakeMode, cx: &mut App) {
        if cx
            .try_global::<Self>()
            .is_some_and(|this| this.mode != mode)
        {
            cx.update_global::<Self, _>(|this, _| this.mode = mode);
            cx.defer(Self::refresh);
        }
    }

    /// Tells whether this process serves the Remote Companion now.
    pub(crate) fn set_companion_serving(serving: bool, cx: &mut App) {
        if cx
            .try_global::<Self>()
            .is_some_and(|this| this.companion_serving != serving)
        {
            cx.update_global::<Self, _>(|this, _| this.companion_serving = serving);
            cx.defer(Self::refresh);
        }
    }

    /// Decides again. Runs on every announced change, so it only reads unless something differs.
    fn refresh(cx: &mut App) {
        let Some(this) = cx.try_global::<Self>() else {
            return;
        };
        let (mode, companion) = (this.mode, this.companion_serving);
        let follows = mode.follows_work(companion);
        if follows != this.work.is_some() {
            let work = follows.then(|| WorkFollower::new(cx));
            cx.update_global::<Self, _>(|this, _| this.work = work);
        }
        let working = follows && Self::is_working(cx);
        let awake = mode.keeps_awake(working, companion);
        if awake != cx.global::<Self>().blocker.is_some() {
            let blocker = if awake { start_blocker() } else { None };
            cx.update_global::<Self, _>(|this, _| this.blocker = blocker);
        }
    }

    /// Whether agents, Creso Pilot, or a routine work in any project.
    fn is_working(cx: &mut App) -> bool {
        let agents = cx
            .chat_state::<AgentRegistry>()
            .map_or(AgentWork::None, |registry| registry.work(SystemTime::now()));
        Self::look_again_after(agents, cx);
        agents != AgentWork::None || activity::is_working(cx)
    }

    /// Arms the timer for the end of a wake-up that is all agents wait for; else drops it.
    fn look_again_after(agents: AgentWork, cx: &mut App) {
        let end = match agents {
            AgentWork::Until(end) => Some(end),
            AgentWork::None | AgentWork::Running => None,
        };
        let armed = cx
            .global::<Self>()
            .work
            .as_ref()
            .and_then(|work| work.wakeup_end.as_ref())
            .map(|(end, _)| *end);
        if end == armed {
            return;
        }
        let timer = end.map(|end| {
            let wait = end
                .duration_since(SystemTime::now())
                .unwrap_or_default()
                .min(MAX_WAIT);
            let task = cx.spawn(async move |cx| {
                cx.background_executor().timer(wait).await;
                cx.update(|cx| {
                    if !cx.has_global::<Self>() {
                        return;
                    }
                    // Forgets this timer first, so an end that is still ahead arms a new one.
                    cx.update_global::<Self, _>(|this, _| {
                        if let Some((_, task)) =
                            this.work.as_mut().and_then(|work| work.wakeup_end.take())
                        {
                            task.detach();
                        }
                    });
                    Self::refresh(cx);
                });
            });
            (end, task)
        });
        cx.update_global::<Self, _>(|this, _| {
            if let Some(work) = &mut this.work {
                work.wakeup_end = timer;
            }
        });
    }

    /// A Pilot or routine runner was added or removed: follows the runners that exist now.
    fn runners_changed(cx: &mut App) {
        // Deferred: this runs inside one of the subscriptions it replaces.
        cx.defer(|cx| {
            if !cx.has_global::<Self>() {
                return;
            }
            cx.update_global::<Self, _>(|this, _| this.work = None);
            Self::refresh(cx);
        });
    }
}

impl WorkFollower {
    fn new(cx: &mut App) -> Self {
        let mut subscriptions =
            activity::observe(cx, KeepAwake::refresh, KeepAwake::runners_changed);
        subscriptions.push(cx.observe_global::<Shared<AgentRegistry>>(KeepAwake::refresh));
        Self {
            _subscriptions: subscriptions,
            wakeup_end: None,
        }
    }
}

fn start_blocker() -> Option<SleepBlocker> {
    SleepBlocker::start()
        .inspect_err(|err| warn!(%err, "Could not start keeping the computer awake"))
        .ok()
}

#[cfg(test)]
mod tests;
