//! The part of the built-in MCP server that needs an editor: what is open here, the settings,
//! and changes of them that an agent proposes.
//!
//! The server itself runs in the chat manager, which asks this editor only when an agent calls
//! one of these tools. Files are read on the background executor.

pub(crate) mod setup;
mod snapshots;

use creso_agents::creso_mcp::model::{CallerIdentity, format_diagnostics, format_editor_state};
use creso_agents::creso_mcp::setup::{TOOL_GET_SETTINGS, TOOL_OPEN_SETTINGS, TOOL_PROPOSE_CHANGES};
use creso_agents::creso_mcp::{TOOL_GET_DIAGNOSTICS, TOOL_GET_EDITOR_STATE, ToolAccess};
use creso_kit::{App, Task};
use serde_json::Value;

/// What an agent reads: a result, or why there is none.
pub(crate) type Answer = Result<String, String>;

/// The tool groups `config` turns on: the read-only tools, delegation (with at least one allowed
/// target), proposing setup changes (only on top of the read-only tools), and proposing MCP
/// servers (only on top of proposing).
pub(crate) fn groups_from_config(config: &creso_core::AppConfig) -> ToolAccess {
    let propose = config.cresoedit_mcp_server && config.agent_setup_changes;
    ToolAccess {
        inspect: config.cresoedit_mcp_server,
        delegate: config.agent_delegation.is_active(),
        propose,
        propose_mcp: propose && config.agent_setup_mcp_servers,
        live: false,
    }
}

/// Answers a tool that the agent of `caller` called.
pub(crate) fn call(
    caller: CallerIdentity,
    tool: String,
    arguments: Value,
    cx: &mut App,
) -> Task<Answer> {
    match tool.as_str() {
        TOOL_GET_EDITOR_STATE | TOOL_GET_DIAGNOSTICS => inspect(caller, tool, arguments, cx),
        TOOL_GET_SETTINGS | TOOL_OPEN_SETTINGS | TOOL_PROPOSE_CHANGES => {
            setup::call(caller, &tool, arguments, cx)
        }
        _ => Task::ready(Err(format!("Unknown tool: {tool}"))),
    }
}

fn inspect(caller: CallerIdentity, tool: String, arguments: Value, cx: &App) -> Task<Answer> {
    let cwd = caller.cwd.clone();
    let canonical = cx.background_executor().spawn(
        #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
        async move {
            std::fs::canonicalize(&cwd).unwrap_or(cwd)
        },
    );
    cx.spawn(async move |cx| {
        let (raw, canonical) = (caller.cwd, canonical.await);
        if tool == TOOL_GET_EDITOR_STATE {
            let open = cx.update(|cx| snapshots::collect_editor_snapshot(&raw, &canonical, cx));
            return encoded(&format_editor_state(&open));
        }
        let found = cx.update(|cx| snapshots::collect_diagnostics_snapshot(&raw, &canonical, cx));
        let format = cx.background_executor().spawn(async move {
            let file = arguments.get("file").and_then(Value::as_str);
            encoded(&format_diagnostics(&found, file, &raw))
        });
        format.await
    })
}

fn encoded(payload: &Value) -> Answer {
    serde_json::to_string_pretty(payload)
        .map_err(|err| format!("Failed to format tool output: {err}"))
}
