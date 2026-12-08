//! Work an agent keeps running between turns (background tasks and a scheduled wake-up), as the
//! companion shows it above the composer and as a badge in the chat list.

use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::{BackgroundTask, BackgroundTaskState, BackgroundWork, ScheduledWakeup};
use serde::{Deserialize, Serialize};

/// Lifecycle state of a background task over `/api/v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundTaskStateDto {
    /// The task runs.
    Running,
    /// The task waits, for example on input.
    Paused,
}

/// One running background task (a background shell command, a monitor, a subagent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundTaskDto {
    /// Agent-assigned task ID, used to stop the task.
    pub id: String,
    /// Short display name.
    pub name: String,
    /// Agent's task type (`"shell"`, `"monitor"`, `"agent"`, …).
    pub kind: String,
    /// Longer description, e.g. the command line.
    pub description: String,
    /// Row text the desktop shows, e.g. `Shell · sleep 60`.
    pub label: String,
    /// Whether the agent accepts a stop request for this task.
    pub can_stop: bool,
    /// Latest state.
    pub state: BackgroundTaskStateDto,
}

impl BackgroundTaskDto {
    /// Maps a task the agent still runs; `None` for a task that has ended.
    #[must_use]
    pub fn from_task(task: &BackgroundTask) -> Option<Self> {
        let state = match task.state {
            BackgroundTaskState::Running => BackgroundTaskStateDto::Running,
            BackgroundTaskState::Paused => BackgroundTaskStateDto::Paused,
            BackgroundTaskState::Completed
            | BackgroundTaskState::Failed
            | BackgroundTaskState::Stopped => return None,
        };
        Some(Self {
            id: task.id.clone(),
            name: task.name.clone(),
            kind: task.kind.clone(),
            description: task.description.clone(),
            label: task.label(),
            can_stop: task.can_stop,
            state,
        })
    }

    /// Running tasks of `work` in the order they started.
    #[must_use]
    pub fn from_work(work: &BackgroundWork) -> Vec<Self> {
        work.tasks().iter().filter_map(Self::from_task).collect()
    }
}

/// A wake-up the agent scheduled for itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundWakeupDto {
    /// Wall-clock time the agent wakes up (UNIX seconds); the companion shows it as a time of day.
    pub at_secs: u64,
    /// Why the agent wants to wake up, as it said (may be empty).
    pub reason: String,
}

impl BackgroundWakeupDto {
    /// The wake-up of `work` that is still pending at `now`.
    #[must_use]
    pub fn from_work(work: &BackgroundWork, now: SystemTime) -> Option<Self> {
        work.wakeup(now).map(Self::from_wakeup)
    }

    fn from_wakeup(wakeup: &ScheduledWakeup) -> Self {
        Self {
            at_secs: wakeup
                .at
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            reason: wakeup.reason.trim().to_owned(),
        }
    }
}

/// Stop request for one background task (`POST …/chats/{chat_id}/background/stop`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopBackgroundTaskRequest {
    /// Agent-assigned ID of the task to stop.
    pub task_id: String,
}

#[cfg(test)]
mod tests;
