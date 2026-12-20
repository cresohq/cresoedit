//! MCP tool names announced in tool calls, for permission requests that leave them out.
//!
//! Claude's ACP adapter names an MCP tool in `_meta.claudeCode.toolName` of the `tool_call` it
//! announces. To a client that declares the AIR client capability (CresoEdit does, for
//! background tasks) the following `session/request_permission` for the same call carries only
//! `_meta.claudeCode.mcpServer`, so CresoEdit could not tell its own read-only tools from other
//! MCP tools and asked the user for each of them. [`AnnouncedTools`] remembers the structured
//! name per tool call ID and completes such a request. The free-form `title` is never used.

use std::collections::{HashMap, VecDeque};

use serde_json::Value;

/// Most open tool calls remembered; the oldest is forgotten first.
const MAX_ANNOUNCED: usize = 256;

/// Structured MCP tool names (`mcp__<server>__<tool>`) of open tool calls, by tool call ID.
#[derive(Debug, Default)]
pub(super) struct AnnouncedTools {
    names: HashMap<String, String>,
    order: VecDeque<String>,
}

impl AnnouncedTools {
    /// Records the MCP tool of a `tool_call` / `tool_call_update`, and forgets it once the call
    /// has finished.
    pub(super) fn observe(&mut self, update: &Value) {
        let Some(id) = update
            .get("toolCallId")
            .or_else(|| update.get("tool_call_id"))
            .and_then(Value::as_str)
        else {
            return;
        };
        if matches!(
            update.get("status").and_then(Value::as_str),
            Some("completed" | "failed")
        ) {
            if self.names.remove(id).is_some() {
                self.order.retain(|known| known != id);
            }
            return;
        }
        let Some(name) = structured_mcp_name(update) else {
            return;
        };
        if self.names.insert(id.to_owned(), name).is_none() {
            self.order.push_back(id.to_owned());
        }
        while self.order.len() > MAX_ANNOUNCED {
            if let Some(oldest) = self.order.pop_front() {
                self.names.remove(&oldest);
            }
        }
    }

    /// A copy of the `session/request_permission` `params` with the announced tool name added,
    /// when the request names no tool itself and its structured MCP server matches the announced
    /// one. `None` leaves the request as it is.
    pub(super) fn complete_permission(&self, params: &Value) -> Option<Value> {
        let tool = params.get("toolCall")?;
        if tool.pointer("/_meta/claudeCode/toolName").is_some() {
            return None;
        }
        let id = tool.get("toolCallId").and_then(Value::as_str)?;
        let name = self.names.get(id)?;
        let server = tool
            .pointer("/_meta/claudeCode/mcpServer/name")
            .and_then(Value::as_str)?;
        if mcp_server_of(name)? != server {
            return None;
        }
        let mut completed = params.clone();
        let claude_code = completed
            .get_mut("toolCall")?
            .as_object_mut()?
            .entry("_meta")
            .or_insert_with(|| Value::Object(serde_json::Map::new()))
            .as_object_mut()?
            .entry("claudeCode")
            .or_insert_with(|| Value::Object(serde_json::Map::new()))
            .as_object_mut()?;
        claude_code.insert(String::from("toolName"), Value::String(name.clone()));
        Some(completed)
    }
}

/// `mcp__<server>__<tool>` from Claude's `toolName` or the AIR `mcp` block of a tool call.
fn structured_mcp_name(update: &Value) -> Option<String> {
    if let Some(name) = update
        .pointer("/_meta/claudeCode/toolName")
        .and_then(Value::as_str)
    {
        return mcp_server_of(name).map(|_| name.to_owned());
    }
    let mcp = update.pointer("/_meta/jetbrains/air/mcp")?;
    let server = mcp.get("server").and_then(Value::as_str)?;
    let tool = mcp.get("tool").and_then(Value::as_str)?;
    let valid = |part: &str| !part.is_empty() && !part.contains("__");
    (valid(server) && valid(tool)).then(|| format!("mcp__{server}__{tool}"))
}

/// The server of an `mcp__<server>__<tool>` name.
fn mcp_server_of(name: &str) -> Option<&str> {
    let (server, tool) = name.strip_prefix("mcp__")?.split_once("__")?;
    (!server.is_empty() && !tool.is_empty()).then_some(server)
}

#[cfg(test)]
mod tests;
