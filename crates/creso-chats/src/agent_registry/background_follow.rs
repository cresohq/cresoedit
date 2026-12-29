//! Final task-state notifications for terminals following agent output.

use std::collections::HashMap;

use async_channel::{Receiver, Sender};
use creso_agents::{AgentEvent, BackgroundTaskState, LocalSessionId};

/// One background task of one agent chat.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct FollowKey {
    pub(super) local_id: LocalSessionId,
    pub(super) task_id: String,
}

/// What an agent event ends for followed tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FollowEnd<'a> {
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
    pub(super) fn from_event(event: &'a AgentEvent) -> Option<Self> {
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

    fn covers(&self, key: &FollowKey) -> bool {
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
pub(super) struct BackgroundFollows {
    waiters: HashMap<FollowKey, Vec<Sender<BackgroundTaskState>>>,
}

impl BackgroundFollows {
    /// Registers a tab that follows `key`; the receiver gets the task's final state, or closes
    /// when the agent is gone.
    pub(super) fn add(&mut self, key: FollowKey) -> Receiver<BackgroundTaskState> {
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
    pub(super) fn waits_for(&self, end: &FollowEnd<'_>) -> bool {
        self.waiters.keys().any(|key| end.covers(key))
    }

    /// Ends the tabs of every task of `local_id`, whose agent CLI was closed.
    pub(super) fn end_session(&mut self, local_id: LocalSessionId) {
        let end = FollowEnd::Session(local_id);
        if self.waits_for(&end) {
            self.end(&end);
        }
    }

    /// Tells the tabs that follow work ended by `end` about it.
    pub(super) fn end(&mut self, end: &FollowEnd<'_>) {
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
