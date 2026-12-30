//! Telling a chat's agent to use CresoEdit's subagents.
//!
//! The full guidance goes once (in the system prompt when the provider has that channel,
//! otherwise with the next message), a short reminder with every later message. Only the
//! prompt sent to the CLI carries them.
//!
//! Free for chats with delegation off: the checks below end at the chat's own switch.

use std::path::Path;

use creso_core::agent_delegation::AgentDelegationSettings;

use super::host::{DelegationHost, DelegationSession};
use super::knowledge::target_problems;
use super::{SessionDelegation, targets};
use crate::LocalSessionId;
use crate::creso_mcp::delegation::{
    DelegationNote, ResolvedTarget, delegation_guidance, delegation_reminder, prompt_with_context,
    prompt_with_note,
};

/// The note for the next message of a chat with delegation state `delegation`.
///
/// `tools_attached` tells whether its CLI runs with the delegation tools. `None` without usable
/// targets: the agent then works as without delegation.
#[must_use]
fn chat_note(
    delegation: &SessionDelegation,
    tools_attached: bool,
    targets: &[ResolvedTarget],
    settings: &AgentDelegationSettings,
    problem: impl Fn(&ResolvedTarget) -> Option<String>,
) -> Option<DelegationNote> {
    if !delegation.enabled || delegation.child.is_some() || !tools_attached {
        return None;
    }
    let reminder = delegation_reminder(targets, problem)?;
    if delegation.guidance_sent {
        return Some(DelegationNote::Reminder(reminder));
    }
    let guidance = delegation_guidance(targets, settings)?;
    Some(DelegationNote::Guidance(format!(
        "{guidance}\n\n{reminder}"
    )))
}

/// The wire prompt with `note` in front, or `None` when the note waits (the user's `prompt` is a
/// slash command, whose arguments it would change).
#[must_use]
pub fn wire_with_note(prompt: &str, wire: &str, note: &DelegationNote) -> Option<String> {
    if prompt.trim_start().starts_with('/') {
        return None;
    }
    prompt_with_note(wire, note)
}

/// The wire prompt with the hidden `context` in front, unless there is none or the user's `prompt`
/// is a slash command, whose arguments it would change.
#[must_use]
pub fn wire_with_context(prompt: &str, wire: String, context: Option<&str>) -> String {
    context
        .filter(|_| !prompt.trim_start().starts_with('/'))
        .and_then(|context| prompt_with_context(&wire, context))
        .unwrap_or(wire)
}

/// The hidden note for the next prompt of chat session `local_id`, if any.
#[must_use]
pub fn next_note<H: DelegationHost>(
    host: &H,
    project: &Path,
    local_id: LocalSessionId,
) -> Option<DelegationNote> {
    let session = host
        .session(project, local_id)
        .filter(|session| session.delegation().enabled && !session.is_hidden())?;
    let settings = host.settings().filter(|settings| settings.is_active())?;
    let problems = target_problems(host.knowledge(), (host.now(), host.time()));
    chat_note(
        session.delegation(),
        session.has_delegation_tools(),
        &targets(host, settings),
        settings,
        |target| problems.of(target),
    )
}

#[cfg(test)]
mod tests;
