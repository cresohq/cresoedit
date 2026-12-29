//! Keeps the computer awake while there is a reason to (Settings → Application → Keep computer
//! awake), and on macOS CresoEdit itself out of App Nap, which slows down programs without a
//! visible window.
//!
//! App Nap is held off while agents work or a paired phone may ask for updates, whatever the
//! setting says and also on battery.
//!
//! Follows changes that are announced anyway: the agent registry, the Pilot and routine runners,
//! and the Companion's start, stop, and devices. Work is only followed while it decides about one
//! of the two.

use std::time::{Duration, SystemTime};

use creso_core::keep_awake::{KeepAwakeMode, NAP_REASON, SleepBlocker};
use creso_kit::platform::prevent_app_nap;
use creso_kit::{ActivityGuard, App, BorrowAppContext, Global, Subscription, Task};
use creso_ui_agents::editor::{AppChats as _, Shared};
use creso_ui_pilot::activity;
use tracing::warn;

use crate::agent_registry::{AgentRegistry, AgentWork};

/// Longest wait before a wake-up's end is compared with the clock again. Timers do not count time
/// while the computer sleeps, so an end that passed meanwhile is noticed within this interval.
const MAX_WAIT: Duration = Duration::from_mins(10);

/// App-wide state of both. Quitting needs no cleanup: the blocks end with the process.
#[derive(Default)]
pub(crate) struct KeepAwake {
    mode: KeepAwakeMode,
    companion: Companion,
    /// Present while there is a reason to stay awake.
    blocker: Option<SleepBlocker>,
    /// Whether the system slows down programs without a visible window (App Nap).
    can_nap: bool,
    /// Present while App Nap is held off.
    nap_guard: Option<ActivityGuard>,
    /// Present while work decides about one of the two.
    work: Option<WorkFollower>,
}

/// What the Remote Companion of this process does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Companion {
    /// Whether this process serves it (not one that stands by for another).
    serving: bool,
    /// Whether at least one device is paired.
    paired: bool,
}

impl Companion {
    /// Whether a phone may ask for updates at any time.
    const fn may_be_asked(self) -> bool {
        self.serving && self.paired
    }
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
        Self::start(mode, cfg!(target_os = "macos"), cx);
    }

    fn start(mode: KeepAwakeMode, can_nap: bool, cx: &mut App) {
        cx.set_global(Self {
            mode,
            can_nap,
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
        Self::update_companion(|companion| companion.serving = serving, cx);
    }

    /// Tells whether at least one device is paired now.
    pub(crate) fn set_companion_paired(paired: bool, cx: &mut App) {
        Self::update_companion(|companion| companion.paired = paired, cx);
    }

    fn update_companion(edit: impl FnOnce(&mut Companion), cx: &mut App) {
        let Some(this) = cx.try_global::<Self>() else {
            return;
        };
        let mut companion = this.companion;
        edit(&mut companion);
        if companion != this.companion {
            cx.update_global::<Self, _>(|this, _| this.companion = companion);
            cx.defer(Self::refresh);
        }
    }

    /// Decides again. Runs on every announced change, so it only reads unless something differs.
    fn refresh(cx: &mut App) {
        let Some(this) = cx.try_global::<Self>() else {
            return;
        };
        let (mode, companion, can_nap) = (this.mode, this.companion, this.can_nap);
        let follows =
            mode.follows_work(companion.serving) || (can_nap && !companion.may_be_asked());
        if follows != this.work.is_some() {
            let work = follows.then(|| WorkFollower::new(cx));
            cx.update_global::<Self, _>(|this, _| this.work = work);
        }
        let working = follows && Self::is_working(cx);
        let awake = mode.keeps_awake(working, companion.serving);
        if awake != cx.global::<Self>().blocker.is_some() {
            let blocker = if awake { start_blocker() } else { None };
            cx.update_global::<Self, _>(|this, _| this.blocker = blocker);
        }
        let responsive = can_nap && (working || companion.may_be_asked());
        if responsive != cx.global::<Self>().nap_guard.is_some() {
            let guard = responsive.then(|| prevent_app_nap(NAP_REASON));
            cx.update_global::<Self, _>(|this, _| this.nap_guard = guard);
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
