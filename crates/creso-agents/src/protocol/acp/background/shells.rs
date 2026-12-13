//! Background shell commands that ACP agents report on their own tool calls, for agents without
//! the Claude adapter's `async_task_*` updates.
//!
//! - GitHub Copilot: a shell call with `rawInput.mode: "async"` returns its shell ID in
//!   `rawOutput.structuredContent.shellId`. When the command ends, Copilot reads it on its own:
//!   a tool result lists a `shell_exit` (`rawOutput.contents`) with the exit code. Its stop tool
//!   is an `execute` call whose only input is the `shellId`.
//! - Qwen Code: a `run_shell_command` call with `rawInput.is_background: true`. When the command
//!   ends, Qwen sends an `agent_message_chunk` whose `_meta.backgroundTask` names the tool call
//!   (`toolUseId`), `kind: "shell"`, and the final `status`.
//!
//! Neither names a file with the output or accepts a stop request from the client. Cursor,
//! `OpenCode`, Antigravity, and Pi report nothing that both starts and ends a background command,
//! so they get no tracker and pay nothing. Grok Build sends its own notifications ([`super::grok`]).

use std::collections::{HashMap, VecDeque};

use serde_json::{Map, Value};

use super::super::mapping::acp_update_kind;
use crate::{BackgroundTask, BackgroundTaskState, ProviderId};

/// Most tool calls kept while waiting for their result.
const MAX_PENDING_CALLS: usize = 32;

/// How an agent reports its background commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellDialect {
    Copilot,
    Qwen,
}

/// A tool call that starts or stops a background command, waiting for its result.
#[derive(Debug)]
enum PendingCall {
    Start {
        command: String,
        label: String,
    },
    /// Copilot's stop tool, with the shell it stops.
    Stop {
        shell_id: String,
    },
}

/// Folds tool calls and agent notices into background shell tasks.
#[derive(Debug, Default)]
pub(in crate::protocol::acp) struct ShellTaskTracker {
    dialect: Option<ShellDialect>,
    /// Calls waiting for their result, oldest first, by tool call ID.
    pending: VecDeque<(String, PendingCall)>,
    /// Commands that run, by task ID.
    running: HashMap<String, BackgroundTask>,
    /// Qwen's own shell IDs and the task each belongs to.
    shell_ids: HashMap<String, String>,
}

impl ShellTaskTracker {
    /// A tracker for `provider`; it does nothing for agents that report no background shells.
    pub(in crate::protocol::acp) fn for_provider(provider: ProviderId) -> Self {
        let dialect = match provider {
            ProviderId::Copilot => Some(ShellDialect::Copilot),
            ProviderId::Qwen => Some(ShellDialect::Qwen),
            _ => None,
        };
        Self {
            dialect,
            ..Self::default()
        }
    }

    /// Applies one session update; returns the tasks that started or ended with it.
    pub(in crate::protocol::acp) fn observe(&mut self, update: &Value) -> Vec<BackgroundTask> {
        let Some(dialect) = self.dialect else {
            return Vec::new();
        };
        match acp_update_kind(update) {
            "tool_call" | "tool_call_update" => self.observe_tool(dialect, update),
            "agent_message_chunk" if dialect == ShellDialect::Qwen => {
                self.qwen_finished(update).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn observe_tool(&mut self, dialect: ShellDialect, update: &Value) -> Vec<BackgroundTask> {
        let Some(call_id) = text(update, "toolCallId") else {
            return Vec::new();
        };
        if let Some(call) = update
            .get("rawInput")
            .and_then(Value::as_object)
            .and_then(|input| pending_call(dialect, update, input))
        {
            self.remember(call_id, call);
        }
        let mut events = Vec::new();
        match update.get("status").and_then(Value::as_str) {
            Some("completed") => {
                if let Some(call) = self.take_pending(call_id) {
                    events.extend(self.finish_call(dialect, call_id, call, update));
                }
            }
            // A failed stop leaves the command as it was.
            Some("failed") => {
                self.take_pending(call_id);
            }
            _ => {}
        }
        // An exit counts whichever way the call that reports it ended.
        if dialect == ShellDialect::Copilot {
            events.extend(self.copilot_exits(update));
        }
        events
    }

    /// A tool call that started or stopped a background command got its result.
    fn finish_call(
        &mut self,
        dialect: ShellDialect,
        call_id: &str,
        call: PendingCall,
        update: &Value,
    ) -> Option<BackgroundTask> {
        match call {
            PendingCall::Start { command, label } => {
                let id = match dialect {
                    ShellDialect::Copilot => {
                        let shell_id = copilot_shell_id(update)?;
                        // Done within its initial wait: it never ran in the background.
                        if copilot_shell_exits(update).any(|(id, _)| id == shell_id) {
                            return None;
                        }
                        shell_id
                    }
                    ShellDialect::Qwen => {
                        if let Some(shell_id) = qwen_shell_id(update) {
                            self.shell_ids.insert(shell_id, call_id.to_owned());
                        }
                        call_id.to_owned()
                    }
                };
                let task = BackgroundTask {
                    id: id.clone(),
                    name: if label.is_empty() {
                        command.clone()
                    } else {
                        label
                    },
                    kind: String::from(BackgroundTask::SHELL_KIND),
                    description: command,
                    can_stop: false,
                    state: BackgroundTaskState::Running,
                    output_file: None,
                };
                self.running.insert(id, task.clone());
                Some(task)
            }
            PendingCall::Stop { shell_id } => self.end(&shell_id, BackgroundTaskState::Stopped),
        }
    }

    /// Copilot commands whose exit a tool result lists.
    fn copilot_exits(&mut self, update: &Value) -> Vec<BackgroundTask> {
        copilot_shell_exits(update)
            .filter_map(|(id, state)| self.end(&id, state))
            .collect()
    }

    /// Qwen's notice that a background command ended.
    fn qwen_finished(&mut self, update: &Value) -> Option<BackgroundTask> {
        let task = update.pointer("/_meta/backgroundTask")?;
        if text(task, "kind")? != BackgroundTask::SHELL_KIND {
            return None;
        }
        let state = BackgroundTaskState::parse(text(task, "status")?)?;
        if !state.is_terminal() {
            return None;
        }
        let id = text(task, "toolUseId")
            .filter(|id| self.running.contains_key(*id))
            .map(ToOwned::to_owned)
            .or_else(|| self.shell_ids.get(text(task, "taskId")?).cloned())?;
        self.end(&id, state)
    }

    fn end(&mut self, id: &str, state: BackgroundTaskState) -> Option<BackgroundTask> {
        let mut task = self.running.remove(id)?;
        self.shell_ids.retain(|_, task_id| task_id != id);
        task.state = state;
        Some(task)
    }

    /// Keeps a call until its result arrives; the oldest goes when full.
    fn remember(&mut self, call_id: &str, call: PendingCall) {
        self.take_pending(call_id);
        if self.pending.len() >= MAX_PENDING_CALLS {
            self.pending.pop_front();
        }
        self.pending.push_back((call_id.to_owned(), call));
    }

    fn take_pending(&mut self, call_id: &str) -> Option<PendingCall> {
        let index = self.pending.iter().position(|(id, _)| id == call_id)?;
        self.pending.remove(index).map(|(_, call)| call)
    }
}

/// Reads a tool call input that starts or stops a background command.
fn pending_call(
    dialect: ShellDialect,
    update: &Value,
    input: &Map<String, Value>,
) -> Option<PendingCall> {
    let starts = match dialect {
        ShellDialect::Copilot => input.get("mode").and_then(Value::as_str) == Some("async"),
        ShellDialect::Qwen => input.get("is_background").and_then(Value::as_bool) == Some(true),
    };
    if starts {
        let command = input
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|command| !command.is_empty())?;
        let label = input
            .get("description")
            .and_then(Value::as_str)
            .map_or_default(str::trim);
        return Some(PendingCall::Start {
            command: command.to_owned(),
            label: label.to_owned(),
        });
    }
    // Copilot's stop tool takes nothing but the shell ID; reading or writing a shell takes more.
    if dialect == ShellDialect::Copilot
        && text(update, "kind") == Some("execute")
        && input.len() == 1
    {
        let shell_id = id_text(input.get("shellId")?)?;
        return Some(PendingCall::Stop { shell_id });
    }
    None
}

/// The shell ID Copilot gives a command it started.
fn copilot_shell_id(update: &Value) -> Option<String> {
    id_text(update.pointer("/rawOutput/structuredContent/shellId")?)
}

/// Shell IDs and final states of the `shell_exit` entries in a Copilot tool result.
fn copilot_shell_exits(update: &Value) -> impl Iterator<Item = (String, BackgroundTaskState)> {
    update
        .pointer("/rawOutput/contents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| text(entry, "type") == Some("shell_exit"))
        .filter_map(|entry| {
            let id = id_text(entry.get("shellId")?)?;
            let failed = entry
                .get("exitCode")
                .and_then(Value::as_i64)
                .is_some_and(|code| code != 0);
            let state = if failed {
                BackgroundTaskState::Failed
            } else {
                BackgroundTaskState::Completed
            };
            Some((id, state))
        })
}

/// Qwen's shell ID from its result `Background shell <id> started …`.
fn qwen_shell_id(update: &Value) -> Option<String> {
    let rest = update
        .get("rawOutput")?
        .as_str()?
        .strip_prefix("Background shell ")?;
    let id = rest.split_whitespace().next()?;
    Some(id.to_owned())
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// An ID sent as a string or a number.
fn id_text(value: &Value) -> Option<String> {
    match value {
        Value::String(id) if !id.is_empty() => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
