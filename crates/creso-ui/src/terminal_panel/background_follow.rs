//! Agent background commands followed in a read-only terminal tab: which task a tab follows,
//! how it learns the task ended, and what the tab shows.
//!
//! Nothing here runs until the user opens such a tab: [`BackgroundFollows`] stays empty
//! until then.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use async_channel::{Receiver, Sender};
use creso_agents::{AgentEvent, BackgroundTask, BackgroundTaskState, LocalSessionId};

/// Program that follows the output file (`tail -n +1 -F <file>`).
pub(super) const FOLLOW_PROGRAM: &str = "tail";

/// Longest task name shown in a tab before it is cut with `…`.
const MAX_TAB_NAME_CHARS: usize = 40;

/// One background task of one agent chat.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct FollowKey {
    pub(crate) local_id: LocalSessionId,
    pub(crate) task_id: String,
}

/// A background command the user asked to read along with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FollowedTask {
    pub(crate) key: FollowKey,
    /// Tab name, from the task.
    pub(crate) name: String,
    /// File the agent CLI writes the command's output to.
    pub(crate) output_file: PathBuf,
}

impl FollowedTask {
    /// The task as a followed command, or `None` when it has no output to read.
    pub(crate) fn from_task(local_id: LocalSessionId, task: &BackgroundTask) -> Option<Self> {
        let output_file = task.followable_output()?.to_path_buf();
        Some(Self {
            key: FollowKey {
                local_id,
                task_id: task.id.clone(),
            },
            name: tab_name(task),
            output_file,
        })
    }
}

/// Arguments for [`FOLLOW_PROGRAM`]: the whole file so far, then new output as it arrives.
///
/// `-F` keeps waiting when the file does not exist yet.
pub(super) fn follow_args(output_file: &Path) -> [OsString; 5] {
    [
        OsString::from("-n"),
        OsString::from("+1"),
        OsString::from("-F"),
        OsString::from("--"),
        output_file.as_os_str().to_owned(),
    ]
}

/// The task's name (or its command line), cut to fit a tab.
fn tab_name(task: &BackgroundTask) -> String {
    let name = [task.name.trim(), task.description.trim()]
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or("Background command");
    let first_line = name.lines().next().unwrap_or(name);
    if first_line.chars().count() <= MAX_TAB_NAME_CHARS {
        return first_line.to_owned();
    }
    let mut cut: String = first_line.chars().take(MAX_TAB_NAME_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// How a followed task ended, as far as the tab knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FollowEnding {
    Completed,
    Failed,
    Stopped,
    /// The task was gone before the agent said how it ended.
    Unknown,
}

impl From<BackgroundTaskState> for FollowEnding {
    fn from(state: BackgroundTaskState) -> Self {
        match state {
            BackgroundTaskState::Completed => Self::Completed,
            BackgroundTaskState::Failed => Self::Failed,
            BackgroundTaskState::Stopped => Self::Stopped,
            BackgroundTaskState::Running | BackgroundTaskState::Paused => Self::Unknown,
        }
    }
}

impl FollowEnding {
    /// Word for the closing line and the panel hint.
    pub(super) const fn verb(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Unknown => "ended",
        }
    }
}

/// Tab strip label: `● name` while the task runs, then how it ended.
pub(super) fn follow_tab_label(name: &str, ended: Option<FollowEnding>) -> String {
    match ended {
        None => format!("● {name}"),
        Some(FollowEnding::Completed) => format!("✓ {name}"),
        Some(FollowEnding::Failed) => format!("✗ {name}"),
        Some(FollowEnding::Stopped | FollowEnding::Unknown) => format!("■ {name}"),
    }
}

/// Dimmed line appended below the output once the task ended.
pub(super) fn ended_notice(ending: FollowEnding) -> String {
    format!("\r\n\x1b[2m[Background task {}]\x1b[0m\r\n", ending.verb())
}

/// Shown in the middle of a follow tab while its command has not written anything yet.
pub(super) const NO_OUTPUT_HINT: &str = "No output yet. The command is still running.";

/// The hint over an empty follow tab: only while the task runs and nothing is on screen or in
/// scrollback. Once it ended, the closing line says so instead.
pub(super) const fn no_output_hint(task_running: bool, has_output: bool) -> Option<&'static str> {
    if task_running && !has_output {
        Some(NO_OUTPUT_HINT)
    } else {
        None
    }
}

/// What an agent event ends for followed tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FollowEnd<'a> {
    /// One task ended.
    Task {
        local_id: LocalSessionId,
        task_id: &'a str,
        state: BackgroundTaskState,
    },
    /// The agent CLI exited: all its tasks are gone.
    Session(LocalSessionId),
}

impl<'a> FollowEnd<'a> {
    /// Reads the end of followed work from an agent event, if it is one.
    pub(crate) fn from_event(event: &'a AgentEvent) -> Option<Self> {
        match event {
            AgentEvent::BackgroundTaskUpdated { local_id, task } if task.state.is_terminal() => {
                Some(Self::Task {
                    local_id: *local_id,
                    task_id: &task.id,
                    state: task.state,
                })
            }
            AgentEvent::Exited { local_id, .. } => Some(Self::Session(*local_id)),
            _ => None,
        }
    }

    pub(crate) fn covers(&self, key: &FollowKey) -> bool {
        match *self {
            Self::Task {
                local_id, task_id, ..
            } => key.local_id == local_id && key.task_id == task_id,
            Self::Session(local_id) => key.local_id == local_id,
        }
    }

    const fn state(&self) -> BackgroundTaskState {
        match *self {
            Self::Task { state, .. } => state,
            Self::Session(_) => BackgroundTaskState::Stopped,
        }
    }
}

/// Open follow tabs waiting for their task to end, by task. Owned by the agent registry.
#[derive(Debug, Default)]
pub(crate) struct BackgroundFollows {
    waiters: HashMap<FollowKey, Vec<Sender<BackgroundTaskState>>>,
}

impl BackgroundFollows {
    /// Registers a tab that follows `key`; the receiver gets the task's final state, or closes
    /// when the agent is gone.
    pub(crate) fn add(&mut self, key: FollowKey) -> Receiver<BackgroundTaskState> {
        // Tabs that were closed in the meantime dropped their receiver.
        self.waiters.retain(|_, senders| {
            senders.retain(|sender| !sender.is_closed());
            !senders.is_empty()
        });
        let (sender, receiver) = async_channel::bounded(1);
        self.waiters.entry(key).or_default().push(sender);
        receiver
    }

    /// Whether any open tab follows work that `end` ends.
    pub(crate) fn waits_for(&self, end: &FollowEnd<'_>) -> bool {
        self.waiters.keys().any(|key| end.covers(key))
    }

    /// Ends the tabs of every task of `local_id`, whose agent CLI was closed.
    pub(crate) fn end_session(&mut self, local_id: LocalSessionId) {
        let end = FollowEnd::Session(local_id);
        if self.waits_for(&end) {
            self.end(&end);
        }
    }

    /// Tells the tabs that follow work ended by `end` about it.
    pub(crate) fn end(&mut self, end: &FollowEnd<'_>) {
        let state = end.state();
        self.waiters.retain(|key, senders| {
            if !end.covers(key) {
                return true;
            }
            for sender in senders.iter() {
                // A full or closed channel already has its answer or no listener.
                let _ = sender.try_send(state);
            }
            false
        });
    }
}

#[cfg(test)]
mod tests;
