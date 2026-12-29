//! Built-in MCP server exposed by CresoEdit to its own agent chats.
//!
//! When enabled in Settings → MCP Servers, CresoEdit starts a user-only local socket listener and
//! attaches `cresoedit --mcp` as the reserved `cresoedit` MCP server to new ACP and Codex
//! sessions. Agents can call read-only tools to inspect other active agents in the same
//! repository, the open editor state, current diagnostics, and CresoEdit's settings without
//! blocking the UI thread, and look up CresoEdit's user documentation (`docs/user/`) and extension developer guide. With
//! Settings → Agents → "Allow agents to propose changes to CresoEdit" on, they can also propose
//! setup changes ([`setup`]) that the user confirms in a dialog.

pub mod delegation;
pub mod docs;
pub mod live;
pub mod model;
pub mod protocol;
pub mod setup;
pub mod transport;

#[cfg(test)]
mod tests;

use std::path::Path;

use crate::mcp::McpServer;

/// Reserved MCP server key used for CresoEdit's built-in read-only server.
pub const CRESOEDIT_MCP_SERVER_KEY: &str = "cresoedit";

/// Environment variable carrying the local endpoint (Unix socket path or Windows pipe name) to
/// `cresoedit --mcp`.
pub const MCP_SOCKET_ENV: &str = "CRESO_MCP_SOCKET";

/// Environment variable carrying the per-session bearer token to `cresoedit --mcp`.
pub const MCP_TOKEN_ENV: &str = "CRESO_MCP_TOKEN";

/// Environment variable naming the tool groups a session may use (`inspect`, `delegate`).
pub const MCP_TOOLS_ENV: &str = "CRESO_MCP_TOOLS";

/// Environment variable carrying the delegation time limit in seconds to `cresoedit --mcp`.
pub const MCP_DELEGATE_TIMEOUT_ENV: &str = "CRESO_MCP_DELEGATE_TIMEOUT";

/// Command-line flag that switches the `cresoedit` binary into stdio MCP bridge mode.
pub const MCP_CLI_ARG: &str = "--mcp";

/// Read-only tool listing active and recently active chats in the same repository.
pub const TOOL_LIST_ACTIVE_AGENTS: &str = "list_active_agents";

/// Read-only tool returning the active file, cursor, selection, and open tabs.
pub const TOOL_GET_EDITOR_STATE: &str = "get_editor_state";

/// Read-only tool returning current diagnostics for one file or all open files.
pub const TOOL_GET_DIAGNOSTICS: &str = "get_diagnostics";

/// Read-only tool searching CresoEdit's user documentation and extension developer guide.
pub const TOOL_SEARCH_DOCS: &str = "search_docs";

/// Read-only tool returning one topic or section of CresoEdit's documentation.
pub const TOOL_GET_DOC: &str = "get_doc";

/// Every read-only tool exposed by CresoEdit's built-in MCP server.
pub const ALL_BUILTIN_TOOLS: &[&str] = &[
    TOOL_LIST_ACTIVE_AGENTS,
    TOOL_GET_EDITOR_STATE,
    TOOL_GET_DIAGNOSTICS,
    TOOL_SEARCH_DOCS,
    TOOL_GET_DOC,
    setup::TOOL_GET_SETTINGS,
    setup::TOOL_OPEN_SETTINGS,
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

/// Tool groups one session may use: the read-only inspection tools, the delegation tools,
/// proposing setup changes, and the tools of a Live call.
///
/// Carried by the session's token, which decides what a call may do; the bridge's environment
/// copy only decides what `tools/list` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent tool groups, one flag each, as listed in MCP_TOOLS_ENV"
)]
pub struct ToolAccess {
    /// Read-only tools (`list_active_agents`, `get_editor_state`, `get_diagnostics`,
    /// `search_docs`, `get_doc`).
    pub inspect: bool,
    /// Delegation tools, including waiting, cancellation and follow-ups.
    pub delegate: bool,
    /// `propose_changes` (never approved automatically).
    pub propose: bool,
    /// `propose_changes` may also add new MCP servers (only together with `propose`).
    pub propose_mcp: bool,
    /// Tools of the agent in a Live call.
    pub live: bool,
}

impl ToolAccess {
    /// Only the read-only tools.
    pub const INSPECT: Self = Self {
        inspect: true,
        delegate: false,
        propose: false,
        propose_mcp: false,
        live: false,
    };

    /// Only the tools of a Live call.
    pub const LIVE: Self = Self {
        inspect: false,
        delegate: false,
        propose: false,
        propose_mcp: false,
        live: true,
    };

    /// Whether no group is allowed.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        !self.inspect && !self.delegate && !self.propose && !self.live
    }

    /// Whether `tool` belongs to an allowed group.
    #[must_use]
    pub fn allows(self, tool: &str) -> bool {
        (self.inspect && ALL_BUILTIN_TOOLS.contains(&tool))
            || (self.delegate && delegation::DELEGATION_TOOLS.contains(&tool))
            || (self.propose && tool == setup::TOOL_PROPOSE_CHANGES)
            || (self.live && live::LIVE_TOOLS.contains(&tool))
    }

    /// Value of [`MCP_TOOLS_ENV`]: the allowed groups (`inspect`, `delegate`, `propose`,
    /// `propose_mcp`, `live`) separated by commas.
    #[must_use]
    pub fn to_env(self) -> String {
        let mut groups = Vec::new();
        if self.inspect {
            groups.push("inspect");
        }
        if self.delegate {
            groups.push("delegate");
        }
        if self.propose {
            groups.push("propose");
        }
        if self.propose && self.propose_mcp {
            groups.push("propose_mcp");
        }
        if self.live {
            groups.push("live");
        }
        groups.join(",")
    }

    /// Reads [`MCP_TOOLS_ENV`]; a missing value means the read-only tools (older launches).
    #[must_use]
    pub fn from_env(value: Option<&str>) -> Self {
        let Some(value) = value else {
            return Self::INSPECT;
        };
        let mut access = Self::default();
        for group in value.split(',').map(str::trim) {
            match group {
                "inspect" => access.inspect = true,
                "delegate" => access.delegate = true,
                "propose" => access.propose = true,
                "propose_mcp" => access.propose_mcp = true,
                "live" => access.live = true,
                _ => {}
            }
        }
        access.propose_mcp &= access.propose;
        access
    }
}

/// Returns `true` when `name` is one of the automatically approved tools of CresoEdit's built-in
/// MCP server. `propose_changes` is not: it goes through the normal permission flow.
#[must_use]
pub fn is_builtin_tool(name: &str) -> bool {
    ALL_BUILTIN_TOOLS.contains(&name)
        || delegation::DELEGATION_TOOLS.contains(&name)
        || live::LIVE_TOOLS.contains(&name)
}

/// Returns `true` when `raw_name` names `propose_changes` of the built-in server, bare or in a
/// qualified form (see [`is_builtin_mcp_tool_name`]).
#[must_use]
pub fn is_propose_tool_name(raw_name: &str) -> bool {
    let trimmed = raw_name.trim();
    let suffix = trimmed
        .strip_prefix("mcp__cresoedit__")
        .or_else(|| trimmed.strip_prefix("cresoedit/"))
        .or_else(|| trimmed.strip_prefix("cresoedit:"))
        .or_else(|| trimmed.strip_prefix("cresoedit."))
        .unwrap_or(trimmed);
    suffix == setup::TOOL_PROPOSE_CHANGES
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
///
/// With delegation, `delegate_timeout_secs` is the time limit of one delegated run: the bridge
/// waits that long for its result, and agents with per-tool timeouts get it as theirs.
#[must_use]
pub fn build_launch_server(
    executable: &Path,
    socket: &Path,
    token: &str,
    access: ToolAccess,
    delegate_timeout_secs: u64,
) -> McpServer {
    let mut env = vec![
        (
            String::from(MCP_SOCKET_ENV),
            socket.to_string_lossy().into_owned(),
        ),
        (String::from(MCP_TOKEN_ENV), token.to_owned()),
        (String::from(MCP_TOOLS_ENV), access.to_env()),
    ];
    if access.delegate {
        env.push((
            String::from(MCP_DELEGATE_TIMEOUT_ENV),
            delegate_timeout_secs.to_string(),
        ));
    }
    let delegate_wait = access
        .delegate
        .then(|| delegate_timeout_secs.saturating_add(DELEGATE_TIMEOUT_MARGIN_SECS));
    // The user may take a while to decide on a proposal.
    let propose_wait = access.propose.then_some(PROPOSAL_WAIT_SECS);
    let live_wait = access.live.then_some(live::LIVE_WAIT_SECS);
    let tool_timeout_secs = delegate_wait.max(propose_wait).max(live_wait);
    McpServer {
        key: String::from(CRESOEDIT_MCP_SERVER_KEY),
        command: executable.to_string_lossy().into_owned(),
        args: vec![String::from(MCP_CLI_ARG)],
        env,
        tool_timeout_secs,
    }
}

/// Longest a `propose_changes` call waits for the user's decision and the changes to apply.
pub const PROPOSAL_WAIT_SECS: u64 = 30 * 60;

/// Extra seconds a delegation call may wait beyond the run's time limit, so CresoEdit's own
/// timeout always answers first with a structured result.
pub const DELEGATE_TIMEOUT_MARGIN_SECS: u64 = 60;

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
        Err(err) => {
            use std::io::Write as _;
            // The agent that started the bridge shows its error output.
            let _ = writeln!(std::io::stderr(), "CresoEdit MCP bridge: {err}");
            Some(1)
        }
    }
}
