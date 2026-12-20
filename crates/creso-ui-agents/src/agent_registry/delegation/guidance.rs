//! Telling a chat's agent to use CresoEdit's subagents.
//!
//! The full guidance goes once (in the system prompt when the provider has that channel,
//! otherwise with the next message), a short reminder with every later message. Only the
//! prompt sent to the CLI carries them.
//!
//! Free for chats with delegation off: the checks below end at the chat's own switch.

use std::path::Path;

use creso_agents::LocalSessionId;
use creso_agents::creso_mcp::delegation::{
    DelegationNote, ResolvedTarget, delegation_guidance, delegation_reminder, prompt_with_note,
    system_prompt_channel,
};
use creso_core::agent_delegation::AgentDelegationSettings;
use gpui_kit::App;

use super::AgentRegistry;
use super::model::SessionDelegation;

/// The note for the next message of a chat with delegation state `delegation`.
///
/// `tools_attached` tells whether its CLI runs with the delegation tools. `None` without usable
/// targets: the agent then works as without delegation.
#[must_use]
pub fn chat_note(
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

impl AgentRegistry {
    /// The current delegation settings when chats can delegate.
    fn active_delegation_settings(cx: &App) -> Option<AgentDelegationSettings> {
        crate::host::config(cx)
            .map(|config| &config.agent_delegation)
            .filter(|settings| settings.is_active())
            .cloned()
    }

    /// The guidance for the system prompt of a new connection of a chat with the delegation
    /// tools, when `provider` has that channel and a target is usable.
    pub(crate) fn launch_guidance(provider: creso_agents::ProviderId, cx: &App) -> Option<String> {
        if !system_prompt_channel(provider) {
            return None;
        }
        let settings = Self::active_delegation_settings(cx)?;
        let targets = Self::delegation_targets(&settings, cx);
        delegation_guidance(&targets, &settings)
    }

    /// The hidden note for the next prompt of chat session `local_id`, if any.
    pub(in crate::agent_registry) fn delegation_note(
        canonical: &Path,
        local_id: LocalSessionId,
        cx: &App,
    ) -> Option<DelegationNote> {
        let session = cx
            .try_global::<Self>()?
            .workspaces
            .get(canonical)?
            .session(local_id)
            .filter(|session| session.delegation.enabled && !session.ephemeral)?;
        let settings = Self::active_delegation_settings(cx)?;
        let targets = Self::delegation_targets(&settings, cx);
        let problems = Self::target_problems(cx);
        chat_note(
            &session.delegation,
            session.mcp.delegation_tools.attached(),
            &targets,
            &settings,
            |target| problems.of(target),
        )
    }
}

#[cfg(test)]
mod tests;
