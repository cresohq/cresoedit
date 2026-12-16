//! Built-in read-only MCP server exposed by CresoEdit to its own agent chats.
//!
//! When enabled in Settings → Agents, CresoEdit starts a user-only local socket listener and
//! attaches `cresoedit --mcp` as the reserved `cresoedit` MCP server to new ACP and Codex
//! sessions. Agents can call read-only tools to inspect other active agents in the same
//! repository, the open editor state, and current diagnostics without blocking the UI thread.

pub mod model;
pub mod protocol;
pub mod transport;

#[cfg(test)]
mod tests;

use std::path::Path;

use crate::mcp::McpServer;

/// Reserved MCP server key used for CresoEdit's built-in read-only server.
pub const CRESOEDIT_MCP_SERVER_KEY: &str = "cresoedit";

/// Environment variable carrying the local Unix socket path to `cresoedit --mcp`.
pub const MCP_SOCKET_ENV: &str = "CRESO_MCP_SOCKET";

/// Environment variable carrying the per-session bearer token to `cresoedit --mcp`.
pub const MCP_TOKEN_ENV: &str = "CRESO_MCP_TOKEN";

/// Command-line flag that switches the `cresoedit` binary into stdio MCP bridge mode.
pub const MCP_CLI_ARG: &str = "--mcp";

/// Read-only tool listing active and recently active chats in the same repository.
pub const TOOL_LIST_ACTIVE_AGENTS: &str = "list_active_agents";

/// Read-only tool returning the active file, cursor, selection, and open tabs.
pub const TOOL_GET_EDITOR_STATE: &str = "get_editor_state";

/// Read-only tool returning current diagnostics for one file or all open files.
pub const TOOL_GET_DIAGNOSTICS: &str = "get_diagnostics";

/// Every tool exposed by CresoEdit's built-in MCP server.
pub const ALL_BUILTIN_TOOLS: &[&str] = &[
    TOOL_LIST_ACTIVE_AGENTS,
    TOOL_GET_EDITOR_STATE,
    TOOL_GET_DIAGNOSTICS,
];

/// Inactive chats (`idle` / `failed`) older than two hours are excluded from `list_active_agents`.
pub const INACTIVE_AGENT_MAX_AGE_SECS: u64 = 2 * 60 * 60;

/// Maximum UTF-8 bytes returned for selected editor text in `get_editor_state`.
pub const MAX_SELECTION_BYTES: usize = 16 * 1024;

/// Maximum open tabs returned in `get_editor_state`.
pub const MAX_OPEN_TABS: usize = 100;

/// Maximum diagnostics returned by `get_diagnostics`.
pub const MAX_DIAGNOSTICS: usize = 100;

/// Maximum edited file paths returned per agent in `list_active_agents`.
pub const MAX_EDITED_FILES_PER_AGENT: usize = 100;

/// Returns `true` when `name` is one of the built-in read-only CresoEdit MCP tools.
#[must_use]
pub fn is_builtin_tool(name: &str) -> bool {
    ALL_BUILTIN_TOOLS.contains(&name)
}

/// Returns `true` when `raw_name` identifies one of the built-in CresoEdit MCP tools in a
/// qualified ACP/MCP naming form (`mcp__cresoedit__<tool>`, `cresoedit/<tool>`,
/// `cresoedit:<tool>`, or `cresoedit.<tool>`).
#[must_use]
pub fn is_builtin_mcp_tool_name(raw_name: &str) -> bool {
    let trimmed = raw_name.trim();
    let suffix = trimmed
        .strip_prefix("mcp__cresoedit__")
        .or_else(|| trimmed.strip_prefix("cresoedit/"))
        .or_else(|| trimmed.strip_prefix("cresoedit:"))
        .or_else(|| trimmed.strip_prefix("cresoedit."));
    suffix.is_some_and(is_builtin_tool)
}

/// Builds the [`McpServer`] launch specification handed to an agent session.
#[must_use]
pub fn build_launch_server(executable: &Path, socket: &Path, token: &str) -> McpServer {
    McpServer {
        key: String::from(CRESOEDIT_MCP_SERVER_KEY),
        command: executable.to_string_lossy().into_owned(),
        args: vec![String::from(MCP_CLI_ARG)],
        env: vec![
            (
                String::from(MCP_SOCKET_ENV),
                socket.to_string_lossy().into_owned(),
            ),
            (String::from(MCP_TOKEN_ENV), token.to_owned()),
        ],
    }
}

/// Runs the stdio MCP bridge when the process was started with `--mcp` as its first argument.
///
/// Returns `Some(exit_code)` when `--mcp` was handled so `main` exits without starting the GUI.
#[must_use]
pub fn run_cli_if_requested() -> Option<u8> {
    let first = std::env::args_os().nth(1)?;
    if first != MCP_CLI_ARG {
        return None;
    }
    match transport::run_stdio_bridge() {
        Ok(()) => Some(0),
        Err(_) => Some(1),
    }
}
