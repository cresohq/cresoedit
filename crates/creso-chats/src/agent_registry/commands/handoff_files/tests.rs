use std::path::PathBuf;

use creso_agents::ProviderId;

use super::{HandoffStep, handoff_step};
use crate::agent_panel::AgentSessionState;
use crate::agent_panel::state::handoff_files::HandoffFiles;

fn session() -> AgentSessionState {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Codex,
        None,
        None,
        "Example".into(),
    );
    session.needs_history_handoff = true;
    session
}

#[test]
fn collects_only_for_an_enabled_handoff() {
    let mut s = session();
    assert_eq!(handoff_step(&s, &[], true), HandoffStep::Collect);
    assert_eq!(handoff_step(&s, &[], false), HandoffStep::SendNow);
    s.needs_history_handoff = false;
    assert_eq!(handoff_step(&s, &[], true), HandoffStep::SendNow);
    let mut ephemeral = session();
    ephemeral.ephemeral = true;
    assert_eq!(handoff_step(&ephemeral, &[], true), HandoffStep::SendNow);
}

#[test]
fn queues_behind_a_running_collection_and_sends_once_the_list_is_ready() {
    let mut s = session();
    s.handoff_files = HandoffFiles::Collecting;
    assert_eq!(handoff_step(&s, &[], true), HandoffStep::Queue);
    s.handoff_files = HandoffFiles::Ready(Vec::new());
    assert_eq!(handoff_step(&s, &[], true), HandoffStep::SendNow);
}
