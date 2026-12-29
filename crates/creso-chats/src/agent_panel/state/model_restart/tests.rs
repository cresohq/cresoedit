use std::path::PathBuf;
use std::time::SystemTime;

use creso_agents::{AgentRunState, ChatMessageRole, ProviderId};

use super::super::AgentSessionState;

fn connected() -> AgentSessionState {
    let mut session = AgentSessionState::new(
        7,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Claude,
        None,
        None,
        "Model".into(),
    );
    session.hub_connected = true;
    session.run_state = AgentRunState::Idle;
    session.selected_model = Some("small".into());
    session
}

#[test]
fn restarts_before_a_prompt_only_when_nothing_is_lost() {
    let mut session = connected();
    assert!(!session.is_model_restart_due(SystemTime::now()));
    session.restart_for_model(Some("large".into()));
    assert!(session.is_model_restart_due(SystemTime::now()));
    session.push_message(ChatMessageRole::User, "hi".into(), Vec::new(), false);
    // Without the agent's own session, the conversation could not be resumed.
    assert!(!session.is_model_restart_due(SystemTime::now()));
    session.remote_session_id = Some("remote".into());
    assert!(session.is_model_restart_due(SystemTime::now()));
    session.run_state = AgentRunState::Working;
    assert!(!session.is_model_restart_due(SystemTime::now()));
}

#[test]
fn a_model_picked_while_connecting_survives_the_restart() {
    let mut session = connected();
    session.run_state = AgentRunState::Connecting;
    session.restart_for_model(Some("large".into()));
    // The agent connects and still reports the model it started on.
    session.run_state = AgentRunState::Idle;
    session.selected_model = Some("small".into());
    assert!(session.is_model_restart_due(SystemTime::now()));
    session.mark_parked();
    assert_eq!(session.selected_model.as_deref(), Some("large"));
    assert!(!session.is_model_restart_due(SystemTime::now()));
}

#[test]
fn a_stopped_agent_needs_no_restart() {
    let mut session = connected();
    session.mark_parked();
    session.restart_for_model(Some("large".into()));
    session.hub_connected = true;
    assert!(!session.is_model_restart_due(SystemTime::now()));
}

#[test]
fn another_provider_does_not_get_the_old_pick() {
    let mut session = connected();
    session.restart_for_model(Some("large".into()));
    session.adopt_switched_provider(8, ProviderId::Codex, None, Some("codex-model".into()));
    session.hub_connected = true;
    assert!(!session.is_model_restart_due(SystemTime::now()));
    session.mark_parked();
    assert_eq!(session.selected_model.as_deref(), Some("codex-model"));
}
