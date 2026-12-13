//! Background shell commands of Grok Build, from its own extension notifications.
//!
//! - `_x.ai/task_backgrounded`: a command went to the background (the agent asked for it, or a
//!   foreground command outlived its wait). `update` names the `task_id`, `command`,
//!   `description`, and the `output_file` Grok writes the output to.
//! - `_x.ai/task_completed`: a background command ended. `update.task_snapshot` has the
//!   `exit_code`, the `signal`, and `explicitly_killed` when someone stopped it.
//! - `_x.ai/task/kill` (client request, `sessionId` + `taskId`): stops a command. Grok answers
//!   `{"result":{"outcome":"killed"}}` and then sends `_x.ai/task_completed`; a task it does not
//!   know is `not_found`, and an unknown session comes back as `{"result":null,"error":…}`.
//!
//! Foreground commands send neither notification. Grok's background subagents and monitors are
//! not shown here.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::{BackgroundTask, BackgroundTaskState, ProviderId};

/// Notification that a command went to the background.
pub(in crate::protocol::acp) const TASK_BACKGROUNDED_METHOD: &str = "_x.ai/task_backgrounded";

/// Notification that a background command ended.
pub(in crate::protocol::acp) const TASK_COMPLETED_METHOD: &str = "_x.ai/task_completed";

/// Request that stops one background command.
pub(in crate::protocol::acp) const TASK_KILL_METHOD: &str = "_x.ai/task/kill";

/// Grok's task kind for a shell command.
const BASH_KIND: &str = "bash";

/// Kill outcome for a task Grok does not know (any more).
const NOT_FOUND_OUTCOME: &str = "not_found";

/// A running background command and the session that owns it.
#[derive(Debug)]
struct RunningTask {
    session_id: Option<String>,
    task: BackgroundTask,
}

/// Folds Grok's task notifications into background shell tasks.
#[derive(Debug, Default)]
pub(in crate::protocol::acp) struct GrokTaskTracker {
    enabled: bool,
    /// Commands that run, by Grok's task ID.
    running: HashMap<String, RunningTask>,
}

impl GrokTaskTracker {
    /// A tracker for `provider`; it does nothing for agents other than Grok.
    pub(in crate::protocol::acp) fn for_provider(provider: ProviderId) -> Self {
        Self {
            enabled: provider == ProviderId::Grok,
            ..Self::default()
        }
    }

    /// Applies one extension notification; returns the task that started or ended with it.
    pub(in crate::protocol::acp) fn observe(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Option<BackgroundTask> {
        if !self.enabled {
            return None;
        }
        let update = params.get("update")?;
        match method {
            TASK_BACKGROUNDED_METHOD => self.backgrounded(params, update),
            TASK_COMPLETED_METHOD => self.completed(update.get("task_snapshot")?),
            _ => None,
        }
    }

    /// Parameters of the `_x.ai/task/kill` request that stops `task_id`, or `None` when it is
    /// not a running Grok command. Commands of a subagent are stopped in its own session.
    pub(in crate::protocol::acp) fn kill_params(
        &self,
        task_id: &str,
        remote_session_id: &str,
    ) -> Option<Value> {
        let running = self.running.get(task_id)?;
        let session_id = running.session_id.as_deref().unwrap_or(remote_session_id);
        Some(json!({ "sessionId": session_id, "taskId": task_id }))
    }

    /// Reads Grok's answer to a kill request for `task_id`.
    ///
    /// Returns the task ended as stopped when Grok no longer knows it (no `_x.ai/task_completed`
    /// follows then), and the error when Grok refused the request.
    pub(in crate::protocol::acp) fn kill_answered(
        &mut self,
        task_id: &str,
        result: &Value,
    ) -> Result<Option<BackgroundTask>, String> {
        if !self.enabled {
            return Ok(None);
        }
        if let Some(error) = result.get("error").and_then(Value::as_str) {
            return Err(error.to_owned());
        }
        if result.pointer("/result/outcome").and_then(Value::as_str) == Some(NOT_FOUND_OUTCOME) {
            return Ok(self.end(task_id, BackgroundTaskState::Stopped));
        }
        Ok(None)
    }

    fn backgrounded(&mut self, params: &Value, update: &Value) -> Option<BackgroundTask> {
        let kind = text(update, "kind").or_else(|| text(update, "task_type"));
        if kind.is_some_and(|kind| kind != BASH_KIND) {
            return None;
        }
        let id = text(update, "task_id")?;
        if self.running.contains_key(id) {
            return None;
        }
        let command = text(update, "command")?;
        let task = BackgroundTask {
            id: id.to_owned(),
            name: text(update, "description").unwrap_or(command).to_owned(),
            kind: String::from(BackgroundTask::SHELL_KIND),
            description: command.to_owned(),
            can_stop: true,
            state: BackgroundTaskState::Running,
            output_file: output_file(update),
        };
        let session_id = text(params, "sessionId").map(ToOwned::to_owned);
        self.running.insert(
            id.to_owned(),
            RunningTask {
                session_id,
                task: task.clone(),
            },
        );
        Some(task)
    }

    fn completed(&mut self, snapshot: &Value) -> Option<BackgroundTask> {
        let id = text(snapshot, "task_id")?;
        let mut task = self.end(id, final_state(snapshot))?;
        if task.output_file.is_none() {
            task.output_file = output_file(snapshot);
        }
        Some(task)
    }

    fn end(&mut self, id: &str, state: BackgroundTaskState) -> Option<BackgroundTask> {
        let mut task = self.running.remove(id)?.task;
        task.state = state;
        Some(task)
    }
}

/// How a command ended: stopped when someone killed it, failed on another signal or a non-zero
/// exit code, completed otherwise.
fn final_state(snapshot: &Value) -> BackgroundTaskState {
    if snapshot.get("explicitly_killed").and_then(Value::as_bool) == Some(true) {
        return BackgroundTaskState::Stopped;
    }
    let failed_exit = snapshot
        .get("exit_code")
        .and_then(Value::as_i64)
        .is_some_and(|code| code != 0);
    if failed_exit || text(snapshot, "signal").is_some() {
        BackgroundTaskState::Failed
    } else {
        BackgroundTaskState::Completed
    }
}

fn output_file(value: &Value) -> Option<PathBuf> {
    text(value, "output_file").map(PathBuf::from)
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests;
