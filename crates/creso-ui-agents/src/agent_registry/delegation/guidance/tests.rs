use creso_agents::ProviderId;
use creso_agents::creso_mcp::delegation::{DelegationNote, ResolvedTarget};
use creso_core::agent_delegation::AgentDelegationSettings;

use super::{chat_note, wire_with_note};
use crate::agent_registry::delegation::model::{ChildLink, SessionDelegation};

fn targets() -> Vec<ResolvedTarget> {
    vec![ResolvedTarget {
        id: String::from("codex"),
        provider: ProviderId::Codex,
        profile: None,
        model: None,
        roles: vec![String::from("review")],
    }]
}

fn note(delegation: &SessionDelegation, attached: bool) -> Option<DelegationNote> {
    chat_note(
        delegation,
        attached,
        &targets(),
        &AgentDelegationSettings::default(),
        |_| None,
    )
}

#[test]
fn full_guidance_once_then_the_reminder() {
    let mut delegation = SessionDelegation::enabled(true);
    let first = note(&delegation, true);
    assert!(matches!(
        &first,
        Some(DelegationNote::Guidance(text))
            if text.contains("- `review` (read-only)") && text.contains("roles: review.")
    ));
    // Delivered in the system prompt or the first message: the reminder follows.
    delegation.guidance_sent = true;
    assert!(matches!(
        note(&delegation, true),
        Some(DelegationNote::Reminder(text)) if text.starts_with("Delegation is on")
    ));
}

#[test]
fn nothing_without_delegation_tools_targets_or_for_subagents() {
    let off = SessionDelegation::enabled(false);
    assert!(note(&off, true).is_none());
    let on = SessionDelegation::enabled(true);
    // Turned on, but the CLI still runs without the tools (it reconnects first).
    assert!(note(&on, false).is_none());
    assert!(
        chat_note(&on, true, &[], &AgentDelegationSettings::default(), |_| {
            None
        })
        .is_none()
    );
    let mut child = SessionDelegation::enabled(true);
    child.child = Some(ChildLink {
        read_only: true,
        run_id: 1,
        parent_chat_id: String::from("chat"),
        launch_call_id: String::from("call"),
        agent: String::from("Codex"),
    });
    assert!(note(&child, true).is_none());
}

#[test]
fn nothing_ready_switches_the_reminder() {
    let mut delegation = SessionDelegation::enabled(true);
    delegation.guidance_sent = true;
    let limited = chat_note(
        &delegation,
        true,
        &targets(),
        &AgentDelegationSettings::default(),
        |_| Some(String::from("Usage limit, resets at 14:30")),
    );
    assert!(matches!(
        limited,
        Some(DelegationNote::Reminder(text))
            if text.contains("no agent is ready: Codex (Usage limit, resets at 14:30)")
                && text.contains("Use your own subagents")
    ));
}

#[test]
fn the_note_waits_for_slash_commands() {
    let reminder = DelegationNote::Reminder(String::from("Delegation is on."));
    assert!(wire_with_note("/compact", "/compact", &reminder).is_none());
    let wire = wire_with_note("Fix it", "history\n\nFix it", &reminder);
    assert!(wire.is_some_and(
        |wire| wire.ends_with("history\n\nFix it") && wire.starts_with("<cresoedit-context>")
    ));
}
