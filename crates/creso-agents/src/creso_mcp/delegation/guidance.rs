//! What a chat with delegation turned on tells its agent, so it actually uses CresoEdit's
//! subagents instead of its CLI's own subagent tool.
//!
//! The full guidance goes once into the provider's system prompt channel (Claude, Codex) or in
//! front of the first message; every later message carries a short reminder. Both are hidden:
//! they are only part of the prompt sent to the CLI, never of the chat's own messages.

use creso_core::agent_delegation::AgentDelegationSettings;

use super::{DELEGATION_INSTRUCTIONS, ResolvedTarget};
use crate::ProviderId;

/// Hidden context added to one sent prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationNote {
    /// The full guidance (first message, or after delegation was turned on).
    Guidance(String),
    /// The short per-message reminder.
    Reminder(String),
}

impl DelegationNote {
    /// The note's text.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Guidance(text) | Self::Reminder(text) => text,
        }
    }
}

/// Whether `provider` takes the guidance through its system prompt channel when a session
/// starts (Claude through `_meta.systemPrompt.append`, Codex through `developerInstructions`).
#[must_use]
pub const fn system_prompt_channel(provider: ProviderId) -> bool {
    matches!(provider, ProviderId::Claude | ProviderId::Codex)
}

/// Roles of `targets` in the order they first appear.
fn roles_of<'a>(targets: impl IntoIterator<Item = &'a ResolvedTarget>) -> Vec<&'a str> {
    let mut roles: Vec<&str> = Vec::new();
    for role in targets.into_iter().flat_map(|target| target.roles.iter()) {
        if !roles.contains(&role.as_str()) {
            roles.push(role);
        }
    }
    roles
}

/// The full guidance for the usable `targets`, or `None` without any (the agent then works as
/// without delegation).
#[must_use]
pub fn delegation_guidance(
    targets: &[ResolvedTarget],
    settings: &AgentDelegationSettings,
) -> Option<String> {
    if targets.is_empty() {
        return None;
    }
    let roles = roles_of(targets);
    let mut text = String::from(
        "CresoEdit delegation is on for this chat. For subagents, use the `delegate_task` tool \
         of the `cresoedit` MCP server (`mcp__cresoedit__delegate_task` in some clients) instead \
         of your own subagent or agent tool. Name a role and CresoEdit picks a ready agent.",
    );
    if roles.contains(&"review") {
        text.push_str(" Use the `review` role for reviews.");
    }
    if roles.is_empty() {
        text.push_str(" No roles are set up: name a target id from `list_delegation_targets`.");
    } else {
        text.push_str("\nRoles:");
        for role in roles {
            let definition = settings.role(role);
            text.push_str("\n- `");
            text.push_str(role);
            text.push('`');
            if definition.read_only {
                text.push_str(" (read-only)");
            }
            if !definition.description.is_empty() {
                text.push_str(": ");
                text.push_str(&definition.description);
            }
        }
    }
    text.push('\n');
    text.push_str(DELEGATION_INSTRUCTIONS);
    Some(text)
}

/// The short reminder for every message, or `None` without usable `targets`.
///
/// `problem` names why a target cannot run now (a usage limit with its reset time); when no
/// target is ready, the reminder says so and tells the agent to use its own subagents.
#[must_use]
pub fn delegation_reminder(
    targets: &[ResolvedTarget],
    problem: impl Fn(&ResolvedTarget) -> Option<String>,
) -> Option<String> {
    if targets.is_empty() {
        return None;
    }
    let mut ready = Vec::new();
    let mut blocked = Vec::new();
    for target in targets {
        match problem(target) {
            Some(problem) => blocked.push(format!("{} ({problem})", target.label())),
            None => ready.push(target),
        }
    }
    if ready.is_empty() {
        return Some(format!(
            "Delegation is on, but no agent is ready: {}. Use your own subagents for now.",
            blocked.join("; ")
        ));
    }
    let roles = roles_of(ready);
    let mut text = String::from(
        "Delegation is on: use `delegate_task` for subagents instead of your own agent tool",
    );
    if roles.is_empty() {
        text.push_str("; name a target id from `list_delegation_targets`.");
    } else {
        text.push_str("; roles: ");
        text.push_str(&roles.join(", "));
        text.push('.');
    }
    Some(text)
}

const NOTE_OPEN: &str = "<cresoedit-context>\n";
const NOTE_CLOSE: &str = "\n</cresoedit-context>\n\n";

/// `prompt` without a leading note from [`prompt_with_note`] (what the user wrote, for example
/// to name the chat).
#[must_use]
pub fn strip_note(mut prompt: &str) -> &str {
    while let Some((_, user)) = prompt
        .strip_prefix(NOTE_OPEN)
        .and_then(|rest| rest.split_once(NOTE_CLOSE))
    {
        prompt = user;
    }
    prompt
}

/// The prompt sent to the CLI with `note` in front, or `None` for a slash command, whose
/// arguments the note would change (the note then waits for the next message).
#[must_use]
pub fn prompt_with_note(prompt: &str, note: &DelegationNote) -> Option<String> {
    prompt_with_context(prompt, note.text())
}

/// [`prompt_with_note`] for any hidden `context`.
#[must_use]
pub fn prompt_with_context(prompt: &str, context: &str) -> Option<String> {
    if prompt.trim_start().starts_with('/') {
        return None;
    }
    Some(format!("{NOTE_OPEN}{context}{NOTE_CLOSE}{prompt}"))
}

#[cfg(test)]
mod tests;
