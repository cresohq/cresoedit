//! Usage limits: moving a run on and skipping accounts known to be limited.

use std::time::Duration;

use super::host::{FakeHost, FakeSession};
use super::{
    answer, cards, delegate, fail_child, has_session, next_note, project, request, status,
};
use crate::delegation::permission::route_permission;
use crate::delegation::{DelegationHost as _, clear_known_limit, note_usage_limit};
use crate::{AgentRunState, ProviderId, SubagentState};

#[test]
fn a_usage_limit_moves_the_run_to_the_next_agent_once() -> Result<(), String> {
    let mut host = FakeHost::new();
    let reply = delegate(&mut host, "review", false)?;
    host.settings.timeout_minutes = 30;
    if let Some(chat) = host.chat_mut(project(), "chat") {
        chat.prompts
            .push(route_permission(&request("r"), 101, "Codex"));
        chat.run_state = AgentRunState::WaitingForApproval;
    }
    assert!(fail_child(
        &mut host,
        project(),
        101,
        "Usage limit reached."
    ));
    assert!(answer(&reply).is_err());
    assert_eq!(
        host.spawned.iter().map(|s| s.provider).collect::<Vec<_>>(),
        vec![ProviderId::Codex, ProviderId::Claude]
    );
    assert!(!has_session(&host, 101) && has_session(&host, 102));
    assert_eq!(
        host.timers.values().collect::<Vec<_>>(),
        vec![&Duration::from_mins(30)]
    );
    let cards_now = cards(&host);
    assert_eq!(cards_now.len(), 1);
    assert!(cards_now.first().is_some_and(|(state, note)| {
        *state == Some(SubagentState::Running)
            && note
                .as_ref()
                .is_some_and(|n| n.contains("retried the task on Claude Code"))
    }));
    // The prompt of the agent that is gone does not block the chat.
    let chat = host.chat(project(), "chat").ok_or("chat gone")?;
    assert_eq!(chat.prompts.len(), 0);
    assert_eq!(chat.run_state, AgentRunState::Working);

    // The second limit ends it: the agent does the task itself.
    assert!(fail_child(
        &mut host,
        project(),
        102,
        "Usage limit reached."
    ));
    let result = answer(&reply)?;
    assert_eq!(status(&result), Some("skipped"));
    assert!(result.get("note").is_some());
    assert_eq!(host.spawned.len(), 2);
    Ok(())
}

#[test]
fn known_limits_skip_an_agent_and_show_why() -> Result<(), String> {
    let mut host = FakeHost::new();
    host.settings.targets.truncate(1);
    let mut codex = FakeSession::new(7, "other", ProviderId::Codex);
    codex.run_state = AgentRunState::Error;
    host.sessions.push(codex);
    note_usage_limit(&mut host, project(), 7, Some("Usage limit reached."));
    let result = answer(&delegate(&mut host, "review", false)?)?;
    assert_eq!(status(&result), Some("skipped"));
    assert_eq!(
        cards(&host).first().and_then(|(state, _)| *state),
        Some(SubagentState::Skipped)
    );
    let note = next_note(&host, project(), 1).ok_or("no note")?;
    assert!(note.text().contains("no agent is ready"));

    clear_known_limit(&mut host, ProviderId::Codex, None);
    let profile = host
        .profiles
        .active_profile(ProviderId::Codex)
        .map(|p| p.id.clone());
    clear_known_limit(&mut host, ProviderId::Codex, profile.as_deref());
    assert!(answer(&delegate(&mut host, "review", false)?).is_err());
    assert_eq!(host.spawned.len(), 1);
    Ok(())
}
