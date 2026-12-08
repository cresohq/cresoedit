//! Work an agent keeps running between turns: background tasks, a scheduled wake-up, and the
//! turns the agent starts on its own when one of them is due.
//!
//! The agent CLI times and runs all of it. CresoEdit only tracks it so the chat can show it and
//! keep the CLI process alive until the work is done.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Claude Code clamps a `ScheduleWakeup` delay to this range (seconds).
const WAKEUP_DELAY_RANGE: (u64, u64) = (60, 3_600);

/// How long a wake-up still counts as pending after its time without a sign that it fired.
///
/// The CLI can fire late while it is busy, and an older CLI does not say which turn a wake-up
/// started. After this window the wake-up no longer keeps the process alive.
pub const WAKEUP_GRACE: Duration = Duration::from_secs(600);

/// A turn that starts this close before the wake-up time is taken as the wake-up's turn.
const WAKEUP_EARLY_TOLERANCE: Duration = Duration::from_secs(30);

/// Lifecycle state of a background task, as the agent reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundTaskState {
    /// The task runs.
    Running,
    /// The task waits, for example on input.
    Paused,
    /// The task finished.
    Completed,
    /// The task failed.
    Failed,
    /// The task was stopped.
    Stopped,
}

impl BackgroundTaskState {
    /// Parses a protocol state name; unknown names return `None`.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "running" => Some(Self::Running),
            "paused" => Some(Self::Paused),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            "stopped" | "cancelled" | "canceled" => Some(Self::Stopped),
            _ => None,
        }
    }

    /// Whether the task has ended.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Stopped)
    }
}

/// One piece of background work (a background shell command, a monitor, a subagent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTask {
    /// Agent-assigned task ID, used to stop the task.
    pub id: String,
    /// Short display name.
    pub name: String,
    /// Agent's task type (`"shell"`, `"monitor"`, `"agent"`, …).
    pub kind: String,
    /// Longer description, e.g. the command line.
    pub description: String,
    /// Whether the agent accepts a stop request for this task.
    pub can_stop: bool,
    /// Latest state.
    pub state: BackgroundTaskState,
    /// File with the task's output, when there is one: written by the agent CLI, or by CresoEdit
    /// for an agent that streams the output instead (Codex).
    pub output_file: Option<PathBuf>,
}

impl BackgroundTask {
    /// Task type of a background shell command.
    pub const SHELL_KIND: &'static str = "shell";

    /// Output file of a background shell command that can be followed while it runs.
    ///
    /// `None` for other task types (monitors, subagents) and for commands without a known file.
    #[must_use]
    pub fn followable_output(&self) -> Option<&Path> {
        if self.kind == Self::SHELL_KIND {
            self.output_file.as_deref()
        } else {
            None
        }
    }

    /// `Shell · sleep 60`: the task type, then what runs. Shown on the desktop and the phone.
    #[must_use]
    pub fn label(&self) -> String {
        let kind = match self.kind.as_str() {
            "shell" => "Shell",
            "monitor" => "Monitor",
            "workflow" => "Workflow",
            "agent" | "subagent" => "Subagent",
            _ => "Background task",
        };
        let name = [self.name.trim(), self.description.trim()]
            .into_iter()
            .find(|text| !text.is_empty());
        match name {
            Some(name) if name != kind => format!("{kind} · {name}"),
            _ => kind.to_owned(),
        }
    }
}

/// A wake-up the agent scheduled for itself (`ScheduleWakeup`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledWakeup {
    /// Wall-clock time the agent wakes up.
    pub at: SystemTime,
    /// Why the agent wants to wake up, as it said.
    pub reason: String,
}

impl ScheduledWakeup {
    /// Builds a wake-up `delay_secs` after `now`, clamped to the range Claude Code allows.
    #[must_use]
    pub fn after(now: SystemTime, delay_secs: u64, reason: String) -> Self {
        let delay = delay_secs.clamp(WAKEUP_DELAY_RANGE.0, WAKEUP_DELAY_RANGE.1);
        Self {
            at: now.checked_add(Duration::from_secs(delay)).unwrap_or(now),
            reason,
        }
    }

    /// Whether the wake-up still counts as pending at `now` (see [`WAKEUP_GRACE`]).
    #[must_use]
    pub fn is_pending(&self, now: SystemTime) -> bool {
        self.at
            .checked_add(WAKEUP_GRACE)
            .is_none_or(|expires| now < expires)
    }
}

/// A change to the scheduled wake-up of a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeupChange {
    /// A new wake-up replaces any earlier one.
    Scheduled(ScheduledWakeup),
    /// The agent cancelled its wake-up.
    Cancelled,
}

/// What started a turn the agent began without a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutonomousTurnCause {
    /// A `ScheduleWakeup` wake-up fired.
    ScheduledWakeup,
    /// Another scheduled task (for example a cron job) fired.
    ScheduledTask,
    /// A background task finished; the summary says which.
    TaskFinished(String),
    /// The agent did not say why.
    Unknown,
}

impl AutonomousTurnCause {
    /// Reads the cause from the agent's description of the turn.
    #[must_use]
    pub fn from_description(description: Option<&str>) -> Self {
        let Some(text) = description.map(str::trim).filter(|text| !text.is_empty()) else {
            return Self::Unknown;
        };
        if text.starts_with("A scheduled wakeup fired") {
            Self::ScheduledWakeup
        } else if text.starts_with("A scheduled task fired") {
            Self::ScheduledTask
        } else if text.starts_with("Claude Code started a turn without a prompt") {
            Self::Unknown
        } else {
            Self::TaskFinished(text.to_owned())
        }
    }

    /// Transcript notice that tells the user why the agent works without a prompt.
    #[must_use]
    pub fn notice(&self) -> String {
        match self {
            Self::ScheduledWakeup => String::from("Scheduled wake-up"),
            Self::ScheduledTask => String::from("Scheduled task"),
            Self::TaskFinished(summary) => format!("Background task finished · {summary}"),
            Self::Unknown => String::from("Started by the agent"),
        }
    }
}

/// Pending work of one live chat. Decides whether its CLI process may be parked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackgroundWork {
    tasks: Vec<BackgroundTask>,
    wakeup: Option<ScheduledWakeup>,
}

impl BackgroundWork {
    /// Running tasks in the order they started.
    #[must_use]
    pub fn tasks(&self) -> &[BackgroundTask] {
        &self.tasks
    }

    /// The scheduled wake-up, if one is pending at `now`.
    #[must_use]
    pub fn wakeup(&self, now: SystemTime) -> Option<&ScheduledWakeup> {
        self.wakeup.as_ref().filter(|wakeup| wakeup.is_pending(now))
    }

    /// Whether the agent still has work that needs its process: a running task or a pending
    /// wake-up.
    #[must_use]
    pub fn keeps_alive(&self, now: SystemTime) -> bool {
        !self.tasks.is_empty() || self.wakeup(now).is_some()
    }

    /// Whether there is nothing to show (an expired wake-up is still listed until cleared).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.tasks.is_empty() && self.wakeup.is_none()
    }

    /// Records the latest state of a task. A finished task is removed. Returns `true` when
    /// anything changed.
    pub fn apply_task(&mut self, task: BackgroundTask) -> bool {
        let existing = self.tasks.iter().position(|known| known.id == task.id);
        match (existing, task.state.is_terminal()) {
            (Some(index), true) => {
                self.tasks.remove(index);
                true
            }
            (None, true) => false,
            (Some(index), false) => self.tasks.get_mut(index).is_some_and(|known| {
                let changed = *known != task;
                *known = task;
                changed
            }),
            (None, false) => {
                self.tasks.push(task);
                true
            }
        }
    }

    /// Applies a scheduled or cancelled wake-up. Returns `true` when anything changed.
    pub fn apply_wakeup(&mut self, change: WakeupChange) -> bool {
        let next = match change {
            WakeupChange::Scheduled(wakeup) => Some(wakeup),
            WakeupChange::Cancelled => None,
        };
        let changed = self.wakeup != next;
        self.wakeup = next;
        changed
    }

    /// The agent started a turn on its own. A fired wake-up (one that is due) is no longer
    /// pending. Returns `true` when anything changed.
    pub fn turn_started(&mut self, cause: &AutonomousTurnCause, now: SystemTime) -> bool {
        let due_within = |window: Duration| {
            self.wakeup.as_ref().is_some_and(|wakeup| {
                now.checked_add(window)
                    .is_none_or(|limit| limit > wakeup.at)
            })
        };
        let fired = match cause {
            // A wake-up the agent sets in this turn is at least the minimum delay away, so it
            // stays pending even when the cause arrives after it.
            AutonomousTurnCause::ScheduledWakeup => {
                due_within(Duration::from_secs(WAKEUP_DELAY_RANGE.0))
            }
            // An older CLI does not name the cause: a due wake-up is the likely one.
            AutonomousTurnCause::Unknown => due_within(WAKEUP_EARLY_TOLERANCE),
            AutonomousTurnCause::ScheduledTask | AutonomousTurnCause::TaskFinished(_) => false,
        };
        if fired {
            self.wakeup = None;
        }
        fired
    }

    /// Forgets all work, e.g. after the CLI process ended. Returns `true` when anything changed.
    pub fn clear(&mut self) -> bool {
        let changed = !self.is_empty();
        self.tasks.clear();
        self.wakeup = None;
        changed
    }
}

#[cfg(test)]
mod tests;
