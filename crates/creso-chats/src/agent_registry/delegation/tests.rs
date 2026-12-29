use std::path::PathBuf;
use std::time::SystemTime;

use creso_agents::ProviderId;

use super::delegation_restart_due;
use crate::agent_panel::AgentSessionState;

#[test]
fn a_changed_delegation_choice_reconnects_only_an_idle_chat() {
    let mut session = AgentSessionState::new(
        1,
        String::from("chat"),
        PathBuf::from("/repo"),
        ProviderId::Codex,
        None,
        None,
        String::from("New chat"),
    );
    session.hub_connected = true;
    session.run_state = creso_agents::AgentRunState::Idle;
    session.remote_session_id = Some(String::from("thread-1"));
    assert!(!delegation_restart_due(&session, true, SystemTime::now()));
    session.delegation.enabled = true;
    assert!(delegation_restart_due(&session, true, SystemTime::now()));
    // Delegation off in Settings: the chat wants no tools, as it started.
    assert!(!delegation_restart_due(&session, false, SystemTime::now()));
    session.run_state = creso_agents::AgentRunState::Working;
    assert!(!delegation_restart_due(&session, true, SystemTime::now()));
    session.run_state = creso_agents::AgentRunState::Idle;
    session.mcp.delegate_wanted = true;
    assert!(!delegation_restart_due(&session, true, SystemTime::now()));
}
