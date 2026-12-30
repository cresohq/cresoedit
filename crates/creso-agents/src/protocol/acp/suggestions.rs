//! ACP `prompt_suggestions_update` parsing.

use serde_json::Value;

use crate::{ProviderId, SessionLaunchSpec};

/// Result of parsing a `prompt_suggestions_update` payload.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ParsedSuggestion {
    /// A non-empty plain-text suggestion was extracted.
    Suggested(String),
    /// The update explicitly cleared suggestions (empty list or blank text in a known shape).
    Cleared,
    /// Unrecognized payload shape: ignore without changing current state.
    Unknown,
}

/// The environment a chat's agent starts with: `extra_env`, and what the agent needs to really
/// deliver suggestions when they are on.
///
/// Claude Code holds them back on its own judgment, for some accounts always (checked with
/// `claude-agent-acp` 0.120.1), unless the user turned them on with this variable. A value from
/// the chat's own environment comes later and wins.
pub(super) fn launch_env(spec: &SessionLaunchSpec) -> Vec<(String, String)> {
    let asks = spec.prompt_suggestions && !spec.oneshot_text;
    let mut env = Vec::new();
    if asks && spec.provider == ProviderId::Claude {
        env.push((
            String::from("CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION"),
            String::from("1"),
        ));
    }
    env.extend_from_slice(&spec.extra_env);
    env
}

/// Reads a next-message suggestion from a `prompt_suggestions_update` session update.
pub(super) fn parse_prompt_suggestions(update: &Value) -> ParsedSuggestion {
    let Some(items) = update.get("suggestions").and_then(Value::as_array) else {
        return ParsedSuggestion::Unknown;
    };
    if items.is_empty() {
        return ParsedSuggestion::Cleared;
    }
    let mut saw_known_shape = false;
    for item in items {
        let Some(prompt) = item.get("prompt").and_then(Value::as_array) else {
            continue;
        };
        let mut text = String::new();
        let mut saw_text_block = false;
        for block in prompt {
            if block.get("type").and_then(Value::as_str) != Some("text") {
                continue;
            }
            let Some(piece) = block.get("text").and_then(Value::as_str) else {
                continue;
            };
            saw_text_block = true;
            text.push_str(piece);
        }
        if !saw_text_block {
            continue;
        }
        saw_known_shape = true;
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return ParsedSuggestion::Suggested(trimmed.to_owned());
        }
    }
    if saw_known_shape {
        ParsedSuggestion::Cleared
    } else {
        ParsedSuggestion::Unknown
    }
}

#[cfg(test)]
mod tests;
