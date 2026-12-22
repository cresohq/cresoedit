//! One execution target per session. Notify the host with a refresh of "status".
use serde::{Deserialize, Serialize};

/// Required session capability.
pub const CAPABILITY: &str = "agent.targets";

/// An execution target offered by an extension.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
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
#[non_exhaustive]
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
#[non_exhaustive]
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
#[non_exhaustive]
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
#[non_exhaustive]
pub struct Status {
    /// Current availability.
    pub state: Phase,
    /// Human-readable detail.
    pub message: String,
}

impl Contribution {
    /// A target `id` shown as `name` with `description`.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: description.into(),
        }
    }
}

impl Prepare {
    /// Prepare the target `id` for the chat `chat_id` from `base` of `repository`.
    pub fn new(
        id: impl Into<String>,
        repository: impl Into<String>,
        base: impl Into<String>,
        chat_id: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            repository: repository.into(),
            base: base.into(),
            chat_id: chat_id.into(),
        }
    }
}

impl Prepared {
    /// A target at `location` on `branch`, reachable at `url`.
    pub fn new(
        location: impl Into<String>,
        url: impl Into<String>,
        branch: impl Into<String>,
    ) -> Self {
        Self {
            location: location.into(),
            url: url.into(),
            branch: branch.into(),
        }
    }
}

impl Status {
    /// The target is in `state`, described by `message`.
    pub fn new(state: Phase, message: impl Into<String>) -> Self {
        Self {
            state,
            message: message.into(),
        }
    }
}
