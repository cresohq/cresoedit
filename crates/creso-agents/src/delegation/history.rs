//! Run results and event-driven waits. A run id always denotes one turn, even
//! when the underlying CLI session is reused for a follow-up.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::book::{DelegationBook, RunEntry};
use crate::creso_mcp::delegation::{
    DelegationOutcome, DelegationStatus, MAX_CHANGED_FILES, WaitMode,
};
use crate::{LocalSessionId, ToolCallInfo};
use serde_json::{Value, json};

pub(super) type Reply = mpsc::SyncSender<Result<Value, String>>;
pub(super) const LIFETIME: Duration = Duration::from_secs(600);
pub(super) const ENDED: &str = "The session ended. Start a new task with delegate_task.";

#[derive(Debug)]
pub(super) struct Finished {
    pub entry: RunEntry,
    pub result: DelegationOutcome,
    ended: Instant,
    available: bool,
    notify: bool,
}

impl Finished {
    pub(super) fn can_continue(&self, now: Instant) -> bool {
        self.available && now.saturating_duration_since(self.ended) < LIFETIME
    }
}

#[derive(Debug)]
struct Waiter {
    ids: Vec<u64>,
    mode: WaitMode,
    reply: Reply,
}

#[derive(Debug, Default)]
pub(super) struct History {
    pub finished: BTreeMap<u64, Finished>,
    waits: BTreeMap<u64, Waiter>,
    next_wait: u64,
}

impl RunEntry {
    pub(super) fn belongs_to(&self, project: &Path, chat: &str) -> bool {
        self.project == project && self.parent_chat_id == chat
    }
}

pub(super) fn titles<'a>(calls: impl Iterator<Item = &'a ToolCallInfo>) -> Vec<String> {
    calls
        .take(MAX_CHANGED_FILES)
        .map(|call| {
            let title = if call.summary.is_empty() {
                &call.name
            } else {
                &call.summary
            };
            title.chars().take(256).collect()
        })
        .collect()
}

impl DelegationBook {
    pub(super) fn waiting(&self, id: u64) -> bool {
        self.history.waits.contains_key(&id)
    }
    pub(super) fn owned(&self, id: u64, project: &Path, chat: &str) -> bool {
        self.runs
            .iter()
            .find(|r| r.run_id == id)
            .or_else(|| self.history.finished.get(&id).map(|r| &r.entry))
            .is_some_and(|r| r.belongs_to(project, chat))
    }

    /// Waits not answered yet.
    pub(super) fn wait_ids(&self) -> Vec<u64> {
        self.history.waits.keys().copied().collect()
    }

    pub(super) fn status(
        &self,
        id: u64,
        now: Instant,
        calls: &impl Fn(&RunEntry) -> Vec<String>,
    ) -> Value {
        if let Some(run) = self.runs.iter().find(|r| r.run_id == id) {
            return json!({"run_id":id, "status":"running", "duration_seconds":now.saturating_duration_since(run.started).as_secs(), "tool_calls":calls(run)});
        }
        self.history
            .finished
            .get(&id)
            .map_or(Value::Null, |r| r.result.to_json())
    }

    fn send_results(
        &self,
        waiter: Waiter,
        now: Instant,
        calls: &impl Fn(&RunEntry) -> Vec<String>,
    ) {
        let results: Vec<_> = waiter
            .ids
            .into_iter()
            .map(|id| self.status(id, now, calls))
            .collect();
        let _ = waiter.reply.try_send(Ok(json!({"runs":results})));
    }

    fn ready(&self, waiter: &Waiter) -> bool {
        let done = |id: &u64| self.history.finished.contains_key(id);
        match waiter.mode {
            WaitMode::Any => waiter.ids.iter().any(done),
            WaitMode::All => waiter.ids.iter().all(done),
        }
    }

    pub(super) fn wait(
        &mut self,
        ids: Vec<u64>,
        mode: WaitMode,
        timeout: Duration,
        reply: Reply,
        now: Instant,
        calls: &impl Fn(&RunEntry) -> Vec<String>,
    ) -> Option<u64> {
        let waiter = Waiter { ids, mode, reply };
        for id in &waiter.ids {
            if let Some(run) = self.history.finished.get_mut(id) {
                run.notify = false;
            }
        }
        if timeout.is_zero() || self.ready(&waiter) {
            self.send_results(waiter, now, calls);
            return None;
        }
        self.history.next_wait = self.history.next_wait.wrapping_add(1);
        let id = self.history.next_wait;
        self.history.waits.insert(id, waiter);
        Some(id)
    }

    pub(super) fn answer_wait(
        &mut self,
        id: u64,
        now: Instant,
        calls: &impl Fn(&RunEntry) -> Vec<String>,
    ) {
        if let Some(waiter) = self.history.waits.remove(&id) {
            self.send_results(waiter, now, calls);
        }
    }

    // Only earlier completions of this chat whose lifetimes intersect this run count.
    // Update both stored results so later waits see the warning on either side.
    pub(super) fn overlap(&mut self, entry: &RunEntry, outcome: &mut DelegationOutcome) {
        if outcome.changed_files.is_empty() {
            return;
        }
        let files: BTreeSet<_> = outcome.changed_files.iter().collect();
        let mut common = BTreeSet::new();
        for other in self.history.finished.values_mut().filter(|r| {
            r.ended >= entry.started && r.entry.belongs_to(&entry.project, &entry.parent_chat_id)
        }) {
            for file in &other.result.changed_files {
                if files.contains(file) {
                    common.insert(file.clone());
                    if !other.result.details.overlap.contains(file) {
                        other.result.details.overlap.push(file.clone());
                    }
                }
            }
        }
        outcome.details.overlap = common.into_iter().collect();
    }

    pub(super) fn complete(
        &mut self,
        mut entry: RunEntry,
        result: DelegationOutcome,
        wake_enabled: bool,
        now: Instant,
        calls: &impl Fn(&RunEntry) -> Vec<String>,
    ) -> Option<String> {
        let id = entry.run_id;
        if let Some(reply) = entry.reply.take() {
            let _ = reply.try_send(Ok(result.to_json()));
        }
        let waited = self.history.waits.values().any(|w| w.ids.contains(&id));
        let notify = entry.background
            && wake_enabled
            && !waited
            && result.status != DelegationStatus::Cancelled;
        let failed = matches!(
            result.status,
            DelegationStatus::Failed | DelegationStatus::TimedOut
        );
        let available = result.status == DelegationStatus::Completed;
        let last = entry.background
            && !self
                .runs
                .iter()
                .any(|r| r.background && r.belongs_to(&entry.project, &entry.parent_chat_id));
        let project = entry.project.clone();
        let chat = entry.parent_chat_id.clone();
        self.history.finished.insert(
            id,
            Finished {
                entry,
                result,
                ended: now,
                available,
                notify,
            },
        );
        let ready: Vec<_> = self
            .history
            .waits
            .iter()
            .filter(|(_, w)| self.ready(w))
            .map(|(id, _)| *id)
            .collect();
        for wait in ready {
            self.answer_wait(wait, now, calls);
        }
        if !(last || failed && notify) {
            return None;
        }
        let mut notices = Vec::new();
        for (id, run) in &mut self.history.finished {
            if run.notify && run.entry.belongs_to(&project, &chat) {
                run.notify = false;
                notices.push(format!("#{id} {}", run.result.status.as_str()));
            }
        }
        (wake_enabled && !notices.is_empty()).then(|| {
            format!(
                "{}{}. Use wait_for_tasks for results.",
                crate::ChatMessage::DELEGATION_WAKE,
                notices.join(", ")
            )
        })
    }

    pub(super) fn release(&mut self, id: u64) -> Option<LocalSessionId> {
        let run = self.history.finished.get_mut(&id)?;
        std::mem::take(&mut run.available).then_some(run.entry.child)
    }

    pub(super) fn silence(&mut self, project: &Path, chat: &str) {
        for run in self
            .history
            .finished
            .values_mut()
            .filter(|r| r.entry.belongs_to(project, chat))
        {
            run.notify = false;
        }
    }

    /// Finished runs of a chat.
    pub(super) fn finished_of_chat(&self, project: &Path, chat: &str) -> Vec<u64> {
        self.history
            .finished
            .iter()
            .filter(|(_, run)| run.entry.belongs_to(project, chat))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Chats of `project` that finished runs belong to.
    pub(super) fn chats_with_results(&self, project: &Path) -> BTreeSet<String> {
        self.history
            .finished
            .values()
            .filter(|run| run.entry.project == project)
            .map(|run| run.entry.parent_chat_id.clone())
            .collect()
    }

    pub(super) fn remove_closed(
        &mut self,
        project: &Path,
        live: impl Fn(&str) -> bool,
    ) -> Vec<(u64, LocalSessionId)> {
        let mut close = Vec::new();
        self.history.finished.retain(|id, run| {
            if run.entry.project != project || live(&run.entry.parent_chat_id) {
                return true;
            }
            if run.available {
                close.push((*id, run.entry.child));
            }
            false
        });
        close
    }
}

#[cfg(test)]
mod tests;
