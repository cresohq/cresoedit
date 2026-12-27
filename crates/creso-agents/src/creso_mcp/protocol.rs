//! JSON-RPC 2.0 MCP protocol handler for CresoEdit's built-in server.

use serde_json::{Value, json};

use super::{
    CRESOEDIT_MCP_SERVER_KEY, TOOL_GET_DIAGNOSTICS, TOOL_GET_DOC, TOOL_GET_EDITOR_STATE,
    TOOL_LIST_ACTIVE_AGENTS, TOOL_SEARCH_DOCS, ToolAccess, delegation, docs, live, setup,
};

/// MCP protocol revision answered when the client omits `protocolVersion`.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Instructions sent in `initialize` so any agent knows when to use CresoEdit's read-only tools
/// without relying on repository rule files.
pub const SERVER_INSTRUCTIONS: &str = concat!(
    "CresoEdit provides read-only tools to inspect the open editor and other agent chats ",
    "working in the same repository (including worktrees). ",
    "Before editing files in a shared repository, or when you encounter unexpected changes ",
    "or unrelated build/test failures, call `list_active_agents` to check whether another ",
    "agent is currently working on those files. ",
    "Call `get_editor_state` when the user refers to the open file, cursor, selection, or open tabs. ",
    "Call `get_diagnostics` to inspect current editor errors and warnings for a file or open files. ",
    "Call `search_docs` when the user asks how CresoEdit works or how to configure it ",
    "(settings, shortcuts, agents, Creso Pilot, routines, extensions, Git, Remote Companion, ",
    "SSH projects, speech input, updates), then `get_doc` to read the matching section, ",
    "and answer from the documentation instead of guessing. ",
    "The documentation also covers building CresoEdit extensions (manifest, SDK, session ",
    "protocol, views, editors, language tools, packaging, publishing): search it before ",
    "writing an extension. ",
    "Call `get_settings` to read CresoEdit's current settings, and `open_settings` to show the ",
    "user a Settings page."
);

/// Outcome of executing one MCP tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolCallOutcome {
    /// Successful tool output text.
    Ok(String),
    /// Failed tool call with an error message for the model.
    Err(String),
}

impl ToolCallOutcome {
    /// Returns the text payload.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Ok(text) | Self::Err(text) => text,
        }
    }

    /// Returns `true` when this outcome represents an error.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        matches!(self, Self::Err(_))
    }
}

/// Tool descriptors returned by `tools/list` for the groups in `access`.
#[must_use]
pub fn tool_definitions_for(access: ToolAccess) -> Value {
    let mut tools = Vec::new();
    if access.inspect
        && let Value::Array(inspect) = tool_definitions()
    {
        tools.extend(inspect);
    }
    if access.delegate {
        tools.extend(delegation::tool_definitions());
    }
    if access.propose {
        tools.extend(setup::tool_definitions(access.propose_mcp));
    }
    if access.live {
        tools.extend(live::tool_definitions());
    }
    Value::Array(tools)
}

/// `initialize` instructions for the groups in `access`.
#[must_use]
pub fn server_instructions(access: ToolAccess) -> String {
    let mut parts = Vec::new();
    if access.inspect {
        parts.push(SERVER_INSTRUCTIONS);
    }
    if access.delegate {
        parts.push(delegation::DELEGATION_INSTRUCTIONS);
    }
    if access.propose {
        parts.push(setup::setup_instructions(access.propose_mcp));
    }
    parts.join(" ")
}

/// Read-only tool descriptors returned by `tools/list`, including read-only MCP annotations.
#[must_use]
pub fn tool_definitions() -> Value {
    let readonly = json!({
        "readOnlyHint": true,
        "idempotentHint": true,
        "openWorldHint": false,
    });
    let sections: Vec<&str> = creso_core::agent_settings::SECTIONS
        .iter()
        .map(|section| section.id)
        .collect();
    let mut tools = json!([
        {
            "name": TOOL_LIST_ACTIVE_AGENTS,
            "description": "List active and recently active (last 2 hours) non-archived agent chats working in the same repository (including worktrees and Creso Pilot runs), with their status, branch, edited files, and last activity time. Call this before editing files in a shared repository or when you see unexpected changes or unrelated failures to avoid colliding with another agent.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false,
            },
            "annotations": readonly,
        },
        {
            "name": TOOL_GET_EDITOR_STATE,
            "description": "Read the active file, cursor position, selected text (size-capped), and open tabs with their unsaved state in the CresoEdit window for this project.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false,
            },
            "annotations": readonly,
        },
        {
            "name": TOOL_GET_DIAGNOSTICS,
            "description": "Read current editor diagnostics (errors, warnings, info, hints) for one file or all open files in this project's window (capped in count).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": {
                        "type": "string",
                        "description": "Optional project-relative or absolute path to filter diagnostics to one file.",
                    }
                },
                "additionalProperties": false,
            },
            "annotations": readonly,
        },
        {
            "name": TOOL_SEARCH_DOCS,
            "description": "Search CresoEdit's user documentation (settings with their config.toml keys and defaults, keyboard shortcuts, agent chats, Creso Pilot, routines and tasks, extensions, Git and GitHub, Local History, Remote Companion, SSH projects, speech input, updates) and the extension developer guide for building CresoEdit extensions (extension.toml manifest, Rust SDK, session protocol, commands and status bar items, views, custom editors, language tools, themes, packaging, publishing, WebAssembly commands). Returns the best matching sections with topic, heading, and a short excerpt; read one with get_doc.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Words to look for, for example `autosave delay` or `emacs keymap`.",
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": docs::MAX_SEARCH_RESULTS,
                        "description": "Most results to return (default 8).",
                    }
                },
                "required": ["query"],
                "additionalProperties": false,
            },
            "annotations": readonly,
        },
        {
            "name": TOOL_GET_DOC,
            "description": format!(
                "Read a topic of CresoEdit's user documentation or extension developer guide as Markdown, or one section of it by heading (size-capped). Topics: {}.",
                docs::topic_ids().join(", ")
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "topic": {
                        "type": "string",
                        "description": "Topic id, as returned by search_docs.",
                    },
                    "heading": {
                        "type": "string",
                        "description": "Optional section heading of the topic, as returned by search_docs. A GitHub anchor such as `text-buffer-editors` works too. Without it the whole topic is returned, cut at a size limit for long topics.",
                    }
                },
                "required": ["topic"],
                "additionalProperties": false,
            },
            "annotations": readonly,
        },
    ]);
    if let Value::Array(list) = &mut tools {
        list.extend(setup::readonly_tool_definitions(&sections, &readonly));
    }
    tools
}

/// Handles one JSON-RPC line from stdin for the read-only tools and returns the JSON-RPC reply,
/// or `None` for blank lines and notifications.
pub fn handle_jsonrpc_line(
    line: &str,
    version: &str,
    call_tool: &mut impl FnMut(&str, &Value) -> ToolCallOutcome,
) -> Option<Value> {
    handle_jsonrpc_line_for(line, version, ToolAccess::INSPECT, call_tool)
}

/// Handles one JSON-RPC line offering the tool groups in `access`.
pub fn handle_jsonrpc_line_for(
    line: &str,
    version: &str,
    access: ToolAccess,
    call_tool: &mut impl FnMut(&str, &Value) -> ToolCallOutcome,
) -> Option<Value> {
    if line.trim().is_empty() {
        return None;
    }
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Some(jsonrpc_error(&Value::Null, -32700, "Parse error"));
    };
    let id = message.get("id")?;
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);

    let result = match method {
        "initialize" => json!({
            "protocolVersion": params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION),
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": CRESOEDIT_MCP_SERVER_KEY,
                "version": version,
            },
            "instructions": server_instructions(access),
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tool_definitions_for(access) }),
        "tools/call" => {
            let Some(tool) = params.get("name").and_then(Value::as_str) else {
                return Some(jsonrpc_error(id, -32602, "Missing tool name"));
            };
            if !access.allows(tool) {
                return Some(jsonrpc_error(id, -32602, "Unknown tool"));
            }
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let outcome = call_tool(tool, &arguments);
            json!({
                "content": [{ "type": "text", "text": outcome.text() }],
                "isError": outcome.is_error(),
            })
        }
        _ => return Some(jsonrpc_error(id, -32601, "Method not found")),
    };

    Some(json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    }))
}

fn jsonrpc_error(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}
