//! Work an agent keeps running between turns: background tasks, a scheduled wake-up, and the
//! turns the agent starts on its own when one of them is due.
//!
//! The agent CLI times and runs all of it. CresoEdit only tracks it so the chat can show it and
//! keep the CLI process alive until the work is done.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{SubagentState, ToolCallInfo};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

/// Told to the agent with the next prompt after the user cancelled its wake-up.
const WAKEUP_CANCELLED_NOTE: &str = "(Note from CresoEdit: the user cancelled the wake-up you scheduled with ScheduleWakeup. It will not fire, so do not wait for it.)";

/// A wake-up the user cancelled while the agent still counts on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CancelledWakeup {
    /// When it was due.
    at: SystemTime,
    /// Its turn started anyway (the CLI kept running for other work) and was stopped, or no
    /// CLI that could still fire it is left.
    fired: bool,
    /// The agent got the note (a prompt went out after the cancel).
    noted: bool,
}

/// Pending work of one live chat. Decides whether its CLI process may be parked.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BackgroundWork {
    tasks: Vec<BackgroundTask>,
    /// Launch call IDs of the agent's own subagents that it reports as working.
    subagents: Vec<String>,
    wakeup: Option<ScheduledWakeup>,
    /// Kept until the agent is told (next prompt) and the CLI can no longer fire it, or until
    /// the agent sets or cancels a wake-up itself.
    cancelled: Option<CancelledWakeup>,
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

    /// Until when the scheduled wake-up counts as pending.
    #[must_use]
    pub fn wakeup_ends(&self) -> Option<SystemTime> {
        self.wakeup.as_ref()?.at.checked_add(WAKEUP_GRACE)
    }

    /// How many tasks and subagents of the agent work.
    #[must_use]
    pub const fn running_count(&self) -> usize {
        self.tasks.len().saturating_add(self.subagents.len())
    }

    /// Whether a task or a subagent of the agent works.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.running_count() > 0
    }

    /// Whether the agent still has work that needs its process: a running task or subagent, or
    /// a pending wake-up.
    #[must_use]
    pub fn keeps_alive(&self, now: SystemTime) -> bool {
        self.is_running() || self.wakeup(now).is_some()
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

    /// Notes from an update of a subagent's launch whether the subagent works. Runs CresoEdit
    /// started itself are left out: they are tracked on their own.
    pub fn observe_subagent(&mut self, call: &ToolCallInfo) {
        let Some(info) = call.subagent.as_ref().filter(|info| info.agent.is_none()) else {
            return;
        };
        let known = self.subagents.iter().position(|id| *id == call.call_id);
        match (info.state, known) {
            (Some(SubagentState::Running), None) => self.subagents.push(call.call_id.clone()),
            (Some(SubagentState::Running), Some(_)) | (None, _) | (_, None) => {}
            (Some(_), Some(index)) => {
                self.subagents.remove(index);
            }
        }
    }

    /// Applies a scheduled or cancelled wake-up. Returns `true` when anything changed.
    ///
    /// The agent decided about its wake-up itself, so a cancellation by the user no longer
    /// needs telling.
    pub fn apply_wakeup(&mut self, change: WakeupChange) -> bool {
        self.cancelled = None;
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
        let fired = self
            .wakeup
            .as_ref()
            .is_some_and(|wakeup| fired_by(wakeup.at, cause, now));
        if fired {
            self.wakeup = None;
        }
        fired
    }

    /// The user cancelled the pending wake-up: it no longer keeps the CLI process alive, and the
    /// agent is told with the next prompt ([`Self::prompt_with_cancelled_note`]). Returns `false` when
    /// no wake-up was pending at `now`.
    pub fn cancel_wakeup(&mut self, now: SystemTime) -> bool {
        let Some(wakeup) = self.wakeup.take_if(|wakeup| wakeup.is_pending(now)) else {
            return false;
        };
        self.cancelled = Some(CancelledWakeup {
            at: wakeup.at,
            fired: false,
            noted: false,
        });
        true
    }

    /// Whether a turn the agent started is the wake-up the user cancelled. The CLI still fires it
    /// when it kept running for other background work, so the caller stops that turn. Answers
    /// `true` once per cancelled wake-up.
    pub fn cancelled_wakeup_fired(&mut self, cause: &AutonomousTurnCause, now: SystemTime) -> bool {
        let Some(cancelled) = self.cancelled.as_mut().filter(|cancelled| !cancelled.fired) else {
            return false;
        };
        cancelled.fired = fired_by(cancelled.at, cause, now);
        let fired = cancelled.fired;
        self.drop_settled_cancel();
        fired
    }

    /// The note that tells the agent its wake-up was cancelled, while it still has to hear it.
    #[must_use]
    pub const fn cancelled_note(&self) -> Option<&'static str> {
        match self.cancelled {
            Some(CancelledWakeup { noted: false, .. }) => Some(WAKEUP_CANCELLED_NOTE),
            _ => None,
        }
    }

    /// `prompt` with the [`Self::cancelled_note`] in front, when there is one.
    #[must_use]
    pub fn prompt_with_cancelled_note(&self, prompt: String) -> String {
        match self.cancelled_note() {
            Some(note) => format!("{note}\n\n{prompt}"),
            None => prompt,
        }
    }

    /// The agent got the note (its prompt went out). A CLI that still runs can still fire the
    /// wake-up, so the record that stops its turn stays.
    pub fn forget_cancelled_note(&mut self) {
        if let Some(cancelled) = self.cancelled.as_mut() {
            cancelled.noted = true;
        }
        self.drop_settled_cancel();
    }

    /// Work of a chat loaded from disk: no CLI runs for it, but a wake-up the user cancelled
    /// (due at `cancelled_secs`, saved with the chat) is still told to the agent.
    #[must_use]
    pub fn restored(cancelled_secs: Option<u64>) -> Self {
        Self {
            cancelled: cancelled_secs.map(|secs| CancelledWakeup {
                at: SystemTime::UNIX_EPOCH
                    .checked_add(Duration::from_secs(secs))
                    .unwrap_or(SystemTime::UNIX_EPOCH),
                fired: true,
                noted: false,
            }),
            ..Self::default()
        }
    }

    /// When the cancelled wake-up was due (UNIX seconds), while the agent still has to hear
    /// about it. Saved with the chat.
    #[must_use]
    pub fn cancelled_note_secs(&self) -> Option<u64> {
        self.cancelled
            .filter(|cancelled| !cancelled.noted)
            .map(|cancelled| {
                cancelled
                    .at
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs())
            })
    }

    /// Forgets the cancel record once the agent was told and nothing can fire it any more.
    fn drop_settled_cancel(&mut self) {
        if self
            .cancelled
            .is_some_and(|cancelled| cancelled.fired && cancelled.noted)
        {
            self.cancelled = None;
        }
    }

    /// Forgets all work, e.g. after the CLI process ended. Returns `true` when anything changed.
    ///
    /// A wake-up the user cancelled is still told to the agent: its saved conversation still
    /// counts on it. No CLI is left to fire it.
    pub fn clear(&mut self) -> bool {
        if let Some(cancelled) = self.cancelled.as_mut() {
            cancelled.fired = true;
        }
        self.drop_settled_cancel();
        let changed = !self.is_empty() || self.is_running();
        self.tasks.clear();
        self.subagents.clear();
        self.wakeup = None;
        changed
    }
}

/// Whether a turn with `cause` that starts at `now` is the wake-up due at `at`.
fn fired_by(at: SystemTime, cause: &AutonomousTurnCause, now: SystemTime) -> bool {
    let due_within = |window: Duration| now.checked_add(window).is_none_or(|limit| limit > at);
    match cause {
        // A wake-up the agent sets in this turn is at least the minimum delay away, so it
        // stays pending even when the cause arrives after it.
        AutonomousTurnCause::ScheduledWakeup => {
            due_within(Duration::from_secs(WAKEUP_DELAY_RANGE.0))
        }
        // An older CLI does not name the cause: a due wake-up is the likely one.
        AutonomousTurnCause::Unknown => due_within(WAKEUP_EARLY_TOLERANCE),
        AutonomousTurnCause::ScheduledTask | AutonomousTurnCause::TaskFinished(_) => false,
    }
}

#[cfg(test)]
mod tests;
