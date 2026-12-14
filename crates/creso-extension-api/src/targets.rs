//! One execution target per session. Notify the host with a refresh of "status".
use serde::{Deserialize, Serialize};

/// Required session capability.
pub const CAPABILITY: &str = "agent.targets";

/// An execution target offered by an extension.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contribution {
    /// Package-local identifier.
    pub id: String,
    /// Picker label.
    pub name: String,
    /// Picker help.
    pub description: String,
}

/// Arguments of the prepare request.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Serialize, Deserialize)]
pub struct Prepare {
    /// Contribution identifier.
    pub id: String,
    /// Local repository root.
    pub repository: String,
    /// Full commit id to start from.
    pub base: String,
    /// Persistent chat identifier.
    pub chat_id: String,
}

/// Successful prepare result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prepared {
    /// Absolute directory or SSH project URI.
    pub location: String,
    /// Absolute Git repository path or SSH URL.
    pub url: String,
    /// Short branch name.
    pub branch: String,
}

/// State reported by status.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Still starting.
    Preparing,
    /// Agent can connect.
    Ready,
    /// Temporarily unavailable.
    Lost,
    /// Permanently closed.
    Ended,
}

/// Answer to status.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Serialize, Deserialize)]
pub struct Status {
    /// Current availability.
    pub state: Phase,
    /// Human-readable detail.
    pub message: String,
}
