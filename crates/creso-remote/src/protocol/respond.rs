//! Answers to a chat's prompts and changes of its options.

use serde::{Deserialize, Serialize};

use crate::Reply;

/// Request payload for changing a model or config option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetConfigOptionRequest {
    /// Config option identifier (e.g. `"model"`, `"reasoning_effort"`, `"mode"`).
    pub option_id: String,
    /// Selected option value.
    pub value: String,
}

/// Request payload for answering a permission request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RespondPermissionRequest {
    /// Correlation request ID.
    pub request_id: String,
    /// Chosen option ID (empty string denies/cancels).
    pub option_id: String,
}

/// Request payload for answering a plan approval request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RespondPlanRequest {
    /// Correlation request ID.
    pub request_id: String,
    /// Whether the plan was accepted.
    pub accepted: bool,
    /// What should be different, for the agent. Only for a request that
    /// [`ChatDetailDto::rejection_reason_for`](crate::ChatDetailDto::rejection_reason_for) names.
    pub reason: Option<String>,
}

/// Whether an answer reached the agent, or why it was refused.
pub type RespondReply = Reply<Result<(), String>>;
