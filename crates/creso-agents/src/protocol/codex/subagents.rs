//! Codex subagents: threads that the main thread spawns, reported on the same connection.
//!
//! - `subAgentActivity` items of the main thread: a subagent started, was interrupted, or
//!   completed (`agentThreadId`, `agentPath`, `model`).
//! - `collabAgentToolCall` items: the main agent's actions on its subagents (`spawnAgent`,
//!   `wait`, `sendInput`, `closeAgent`, …) with `receiverThreadIds`.
//! - Every notification of a subagent's thread carries that thread's `threadId`. Its items
//!   become the calls of its block; nothing else of it reaches the main chat (a subagent's
//!   `turn/completed` must not end the main turn).

use std::collections::HashMap;

use async_channel::Sender;
use serde_json::Value;

use super::mapping::map_notification;
use crate::{
    AgentEvent, LocalSessionId, SubagentInfo, SubagentState, ToolCallInfo, ToolCallStatus,
};

/// Where a Codex notification belongs.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum CodexRoute {
    /// The main thread's notification; handle it as usual.
    Main,
    /// A subagent's notification that is not shown.
    Drop,
    /// Replaced by these tool call updates.
    Tools(Vec<ToolCallInfo>),
}

/// Subagent threads of one Codex session.
#[derive(Debug, Default)]
pub(super) struct CodexSubagents {
    /// Subagent thread ID → launch call ID.
    launches: HashMap<String, String>,
}

impl CodexSubagents {
    /// Handles a subagent's notification, sending its tool call updates; returns whether it
    /// did. The main thread's notifications are left to the caller.
    pub(super) fn forward(
        &mut self,
        local_id: LocalSessionId,
        method: &str,
        params: &Value,
        main_thread: &str,
        event_tx: &Sender<AgentEvent>,
    ) -> bool {
        match self.route(method, params, main_thread) {
            CodexRoute::Main => false,
            CodexRoute::Drop => true,
            CodexRoute::Tools(tools) => {
                for tool_call in tools {
                    let _ = event_tx.send_blocking(AgentEvent::ToolCallUpdated {
                        local_id,
                        tool_call,
                    });
                }
                true
            }
        }
    }

    /// Sorts one notification of the session whose main thread is `main_thread`.
    pub(super) fn route(&mut self, method: &str, params: &Value, main_thread: &str) -> CodexRoute {
        let thread = params.get("threadId").and_then(Value::as_str);
        match thread {
            Some(thread) if !thread.is_empty() && thread != main_thread => {
                self.child_notification(thread, method, params)
            }
            _ => self.main_notification(method, params),
        }
    }

    fn main_notification(&mut self, method: &str, params: &Value) -> CodexRoute {
        if !matches!(method, "item/started" | "item/completed") {
            return CodexRoute::Main;
        }
        let Some(item) = params.get("item") else {
            return CodexRoute::Main;
        };
        let completed = method == "item/completed";
        match item.get("type").and_then(Value::as_str) {
            Some("subAgentActivity") => self.activity(item),
            Some("collabAgentToolCall") => self.collab_call(item, completed),
            _ => CodexRoute::Main,
        }
    }

    /// `subAgentActivity`: opens the block when a subagent starts, closes it when it ends.
    fn activity(&mut self, item: &Value) -> CodexRoute {
        let field = |name: &str| item.get(name).and_then(Value::as_str).unwrap_or_default();
        let thread = field("agentThreadId");
        if thread.is_empty() {
            return CodexRoute::Drop;
        }
        let (status, state) = match field("kind") {
            "started" | "interacted" => (ToolCallStatus::Running, SubagentState::Running),
            "completed" => (ToolCallStatus::Completed, SubagentState::Completed),
            "interrupted" => (ToolCallStatus::Failed, SubagentState::Stopped),
            _ => return CodexRoute::Drop,
        };
        let known = self.launches.get(thread).cloned();
        if known.is_none() && state != SubagentState::Running {
            return CodexRoute::Drop;
        }
        let call_id = known.unwrap_or_else(|| field("id").to_owned());
        if call_id.is_empty() {
            return CodexRoute::Drop;
        }
        self.launches
            .entry(thread.to_owned())
            .or_insert_with(|| call_id.clone());
        let mut tool = tool(&call_id, "subagent", status);
        tool.summary = agent_name(field("agentPath")).unwrap_or_default();
        tool.subagent = Some(SubagentInfo {
            label: agent_name(field("agentPath")).unwrap_or_default(),
            state: Some(state),
            ..SubagentInfo::default()
        });
        CodexRoute::Tools(vec![tool])
    }

    /// `collabAgentToolCall`: a spawn is a launch; other actions are short rows.
    fn collab_call(&mut self, item: &Value, completed: bool) -> CodexRoute {
        let field = |name: &str| item.get(name).and_then(Value::as_str).unwrap_or_default();
        let call_id = field("id");
        if call_id.is_empty() {
            return CodexRoute::Drop;
        }
        let status = match (field("status"), completed) {
            ("failed" | "interrupted", _) => ToolCallStatus::Failed,
            (_, true) => ToolCallStatus::Completed,
            _ => ToolCallStatus::Running,
        };
        let action = field("tool");
        let mut call = tool(call_id, "subagent", status);
        call.summary = String::from(collab_summary(action));
        if action == "spawnAgent" {
            let receivers = item
                .get("receiverThreadIds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str);
            for thread in receivers {
                self.launches
                    .entry(thread.to_owned())
                    .or_insert_with(|| call_id.to_owned());
            }
            call.subagent = Some(SubagentInfo {
                prompt: item
                    .get("prompt")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                ..SubagentInfo::default()
            });
        }
        CodexRoute::Tools(vec![call])
    }

    /// A notification of a subagent's thread: its items become the block's calls.
    fn child_notification(&self, thread: &str, method: &str, params: &Value) -> CodexRoute {
        let Some(launch) = self.launches.get(thread) else {
            return CodexRoute::Drop;
        };
        if !matches!(method, "item/started" | "item/completed") {
            return CodexRoute::Drop;
        }
        let item = params.get("item");
        let item_type = item.and_then(|i| i.get("type")).and_then(Value::as_str);
        if item_type == Some("agentMessage") {
            let final_answer =
                item.and_then(|i| i.get("phase")).and_then(Value::as_str) == Some("final_answer");
            let text = item
                .and_then(|i| i.get("text"))
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty());
            return match (method == "item/completed" && final_answer, text) {
                (true, Some(text)) => {
                    // Pending keeps the launch's status (see `ToolCallInfo::merge_update`).
                    let mut update = tool(launch, "", ToolCallStatus::Pending);
                    update.subagent = Some(SubagentInfo {
                        answer: Some(text.to_owned()),
                        ..SubagentInfo::default()
                    });
                    CodexRoute::Tools(vec![update])
                }
                _ => CodexRoute::Drop,
            };
        }
        if item_type == Some("subAgentActivity") {
            return CodexRoute::Drop;
        }
        match map_notification(0, method, params) {
            Some(AgentEvent::ToolCallUpdated { mut tool_call, .. }) => {
                tool_call.parent_call_id = Some(launch.clone());
                CodexRoute::Tools(vec![tool_call])
            }
            _ => CodexRoute::Drop,
        }
    }
}

/// `/root/count_files` → `count_files`.
fn agent_name(path: &str) -> Option<String> {
    path.rsplit('/')
        .find(|segment| !segment.is_empty() && *segment != "root")
        .map(str::to_owned)
}

fn collab_summary(action: &str) -> &'static str {
    match action {
        "spawnAgent" => "Start subagent",
        "wait" => "Wait for subagents",
        "sendInput" | "sendMessage" | "followupTask" => "Message subagent",
        "resumeAgent" => "Resume subagent",
        "closeAgent" => "Close subagent",
        "interruptAgent" => "Interrupt subagent",
        "listAgents" => "List subagents",
        _ => "Subagent action",
    }
}

fn tool(call_id: &str, name: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: call_id.to_owned(),
        name: name.to_owned(),
        status,
        ..ToolCallInfo::default()
    }
}

#[cfg(test)]
mod tests;
