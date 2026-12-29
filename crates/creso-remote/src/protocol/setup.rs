//! Changes of CresoEdit's setup that an agent proposes, and the answer of a phone.

use serde::{Deserialize, Serialize};

/// An open proposal, as the dialog on the computer shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupProposalDto {
    /// Names this proposal in the answer. A proposal that is shown again has a new one.
    pub request_id: String,
    /// Why the agent wants the changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The changes, in the order of the dialog.
    pub changes: Vec<SetupChangeDto>,
}

/// One change of a proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupChangeDto {
    /// What kind of thing changes (`Setting`, `Extension`).
    pub area: String,
    /// Which one (`terminal.font_size`).
    pub title: String,
    /// The value now. `None` when the change adds something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<String>,
    /// The value it gets.
    pub new: String,
    /// What the user should know about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Whether it is checked when the proposal opens.
    pub checked: bool,
    /// It can only be confirmed on the computer: a new MCP server runs a program there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_computer: bool,
}

/// Body of `POST …/chats/{chat_id}/setup`. It says which changes are applied, never their values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RespondSetupRequest {
    /// The proposal the user saw.
    pub request_id: String,
    /// `false` rejects all changes.
    pub accepted: bool,
    /// The positions of the checked changes in [`SetupProposalDto::changes`].
    #[serde(default)]
    pub checked: Vec<usize>,
}
