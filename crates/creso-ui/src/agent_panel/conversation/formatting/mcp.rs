//! Readable names and arguments for MCP tool calls in the chat timeline.

use creso_agents::{McpCall, ToolCallInfo};
use serde_json::Value;

/// Display name of an MCP server: the label CresoEdit attached it with, else its key made
/// readable (`github` → `GitHub`, `my_server` → `My server`).
pub(in crate::agent_panel::conversation) fn mcp_server_label(
    server: &str,
    known: &[(String, String)],
) -> String {
    if let Some((_, label)) = known.iter().find(|(key, _)| key == server) {
        return label.clone();
    }
    match server.to_ascii_lowercase().as_str() {
        "cresoedit" => return String::from("CresoEdit"),
        "github" => return String::from("GitHub"),
        "gitlab" => return String::from("GitLab"),
        _ => {}
    }
    let spaced = server.replace(['_', '-'], " ");
    let mut chars = spaced.trim().chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Tool name in words: `list_issues` and `listIssues` become `list issues`.
pub(in crate::agent_panel::conversation) fn mcp_tool_label(tool: &str) -> String {
    let mut label = String::with_capacity(tool.len() + 4);
    let mut previous_lower = false;
    for ch in tool.trim().chars() {
        if ch == '_' || ch == '-' {
            if !label.ends_with(' ') {
                label.push(' ');
            }
            previous_lower = false;
        } else if ch.is_uppercase() && previous_lower {
            label.push(' ');
            label.extend(ch.to_lowercase());
            previous_lower = false;
        } else {
            label.push(ch);
            previous_lower = ch.is_lowercase() || ch.is_ascii_digit();
        }
    }
    label.trim().to_owned()
}

/// Row title of an MCP call: `GitHub · list issues`.
pub(in crate::agent_panel::conversation) fn describe_mcp_call(
    call: &McpCall,
    known: &[(String, String)],
) -> String {
    let server = mcp_server_label(&call.server, known);
    let tool = mcp_tool_label(&call.tool);
    match (server.is_empty(), tool.is_empty()) {
        (false, false) => format!("{server} · {tool}"),
        (true, false) => tool,
        (false, true) => server,
        (true, true) => String::from(tr!("agents.mcp.mcp_tool")),
    }
}

/// Arguments for the expanded call: `key: value` lines for a flat object, else pretty JSON.
/// Text that is not JSON (for example cut off) is shown as it is.
pub(in crate::agent_panel::conversation) fn mcp_arguments_display(arguments: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(arguments) else {
        return arguments.to_owned();
    };
    if let Value::Object(map) = &value
        && !map.is_empty()
        && map
            .values()
            .all(|item| !matches!(item, Value::Object(_) | Value::Array(_)))
    {
        return map
            .iter()
            .map(|(key, item)| match item {
                Value::String(text) => format!("{key}: {text}"),
                other => format!("{key}: {other}"),
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| arguments.to_owned())
}

/// The tool every call of a group goes to, when they all call the same MCP tool.
pub(in crate::agent_panel::conversation) fn shared_mcp_tool<'a>(
    calls: impl IntoIterator<Item = &'a ToolCallInfo>,
) -> Option<&'a McpCall> {
    let mut calls = calls.into_iter();
    let first = calls.next()?.mcp.as_ref()?;
    calls
        .all(|call| {
            call.mcp
                .as_ref()
                .is_some_and(|mcp| mcp.server == first.server && mcp.tool == first.tool)
        })
        .then_some(first)
}

/// What a chat says about its MCP servers: the attached ones, and that new chats get other ones
/// after a change. `None` when there is nothing to say.
pub(crate) fn chat_label(labels: &[String], changed: bool) -> Option<String> {
    let attached = (!labels.is_empty())
        .then(|| tr!("extensions.extension_mcp.mcp", labels = labels.join(", ")));
    match (attached, changed) {
        (None, false) => None,
        (Some(attached), false) => Some(attached),
        (Some(attached), true) => Some(tr!(
            "extensions.extension_mcp.mcp_servers_changed_new_chats_use_2",
            attached
        )),
        (None, true) => Some(String::from(tr!(
            "extensions.extension_mcp.mcp_servers_changed_new_chats_use"
        ))),
    }
}
