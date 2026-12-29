//! The MCP servers of a session.

use serde::{Deserialize, Serialize};

/// The MCP servers a session was started with, as shown in the agent panel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMcp {
    /// External server labels.
    pub labels: Vec<String>,
    /// External server keys (as agents name them in tool calls) with their labels.
    pub server_labels: Vec<(String, String)>,
    /// Fingerprint of the attached servers, or zero when there are none.
    pub fingerprint: u64,
    /// Whether CresoEdit's built-in MCP server was attached.
    pub builtin_attached: bool,
    /// Whether the chat wanted the delegation tools when its CLI started.
    pub delegate_wanted: bool,
    /// Whether the agent started while no editor was open that knows its project.
    #[serde(default)]
    pub without_editor: bool,
    /// Whether the delegation tools were actually attached, and the guidance with them.
    pub delegation_tools: DelegationTools,
}

/// The delegation tools a session started with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegationTools {
    /// None (delegation off, the MCP server not running, or a project on an SSH host).
    #[default]
    Missing,
    /// Attached; the agent still needs the guidance with a message.
    Attached,
    /// Attached, with the guidance in the session's system prompt.
    Guided,
}

impl DelegationTools {
    /// Whether the agent has the delegation tools.
    #[must_use]
    pub const fn attached(self) -> bool {
        !matches!(self, Self::Missing)
    }
}
