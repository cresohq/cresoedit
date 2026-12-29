use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::path::PathBuf;
use std::time::SystemTime;

use creso_agents::{AgentRunState, ProviderId};

use super::{AgentSessionState, hash_session_remote_state, session_to_chat_detail};

fn fingerprint(session: &AgentSessionState) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_session_remote_state(session, SystemTime::now(), &mut hasher);
    hasher.finish()
}

fn steering_flags(session: &AgentSessionState) -> (bool, bool) {
    let detail = session_to_chat_detail("workspace", session, 0, None, SystemTime::now());
    (detail.offers_steering, detail.can_steer)
}

#[test]
fn remote_chat_detail_reports_steering_like_the_desktop() {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Claude,
        None,
        None,
        "Chat".into(),
    );
    session.run_state = AgentRunState::Working;
    let id = session.prompt_queue.enqueue("Use v2".into(), Vec::new());
    assert_eq!(steering_flags(&session), (false, false));
    let unsupported = fingerprint(&session);

    session.supports_steering = true;
    assert_eq!(steering_flags(&session), (true, true));
    let steerable = fingerprint(&session);
    assert_ne!(unsupported, steerable);

    session.rewinding = true;
    assert_eq!(steering_flags(&session), (true, false));
    assert_ne!(fingerprint(&session), steerable);
    session.rewinding = false;

    session.needs_history_handoff = true;
    assert_eq!(steering_flags(&session), (true, false));
    assert_ne!(fingerprint(&session), steerable);
    session.needs_history_handoff = false;

    session.run_state = AgentRunState::WaitingForApproval;
    assert_eq!(steering_flags(&session), (true, false));
    assert_ne!(fingerprint(&session), steerable);
    session.run_state = AgentRunState::Working;
    assert_eq!(fingerprint(&session), steerable);

    session.send_now = Some(id);
    assert_eq!(steering_flags(&session), (true, false));

    session.send_now = None;
    session.run_state = AgentRunState::Idle;
    assert_eq!(steering_flags(&session), (false, false));
}
