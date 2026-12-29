//! Usage-limit reset credits of the Codex accounts.

use serde::{Deserialize, Serialize};

/// Why a redemption got no answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedeemError {
    /// The Codex CLI or the account is missing.
    CliMissing,
    /// The account is not signed in with `ChatGPT`.
    SignInNeeded,
    /// Anything else, in the words of Codex or the system.
    Failed(String),
}

impl RedeemError {
    /// Reads the reason from what Codex or the system said.
    #[must_use]
    pub fn from_message(message: String) -> Self {
        let lower = message.to_ascii_lowercase();
        let mentions = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        if mentions(&[
            "authentication required",
            "not signed in",
            "not logged in",
            "requires sign-in",
        ]) {
            Self::SignInNeeded
        } else if mentions(&["not installed"]) {
            Self::CliMissing
        } else {
            Self::Failed(message)
        }
    }
}
