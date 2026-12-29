use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::path::PathBuf;

use creso_agents::{AgentProfilesConfig, ChatMessageRole, ProviderId};

use super::set_marked;
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::StoreLoadState;
use crate::agent_registry::Used;
use crate::agent_registry::runtime::WorkspaceAgentRuntime;
use crate::agent_registry::snapshot::{SwitchContext, hash_workspace_remote_state};

fn runtime(with_message: bool) -> WorkspaceAgentRuntime {
    let cwd = PathBuf::from("/nonexistent/creso-mark");
    let mut session = AgentSessionState::new(
        1,
        String::from("codex-1"),
        cwd.clone(),
        ProviderId::Codex,
        None,
        None,
        String::from("#1"),
    );
    if with_message {
        session.push_message(
            ChatMessageRole::User,
            String::from("hello"),
            Vec::new(),
            false,
        );
    }
    let mut runtime = WorkspaceAgentRuntime::new(&cwd, true);
    runtime.load_state = StoreLoadState::Loaded;
    runtime.sessions.push(session);
    runtime
}

#[test]
fn a_mark_is_saved_without_moving_the_chat_in_the_lists() -> Result<(), &'static str> {
    let mut runtime = runtime(true);
    let (mut first, _) = runtime.take_save(1, Used::Now).ok_or("nothing to save")?;
    first.updated_at_secs = 100;
    runtime.saved.note_loaded_for_test(&first);
    assert!(set_marked(&mut runtime, 1, true));
    assert!(!set_marked(&mut runtime, 1, true), "it is set already");
    let (chat, _) = runtime
        .take_save(1, Used::Before)
        .ok_or("nothing to save")?;
    assert_eq!((chat.marked, chat.updated_at_secs), (true, 100));
    assert!(!set_marked(&mut runtime, 9, true), "no such chat");
    Ok(())
}

#[test]
fn an_empty_chat_is_marked_without_being_saved() {
    let mut runtime = runtime(false);
    assert!(set_marked(&mut runtime, 1, true));
    assert!(runtime.take_save(1, Used::Before).is_none());
}

#[test]
fn a_mark_changes_the_companion_fingerprint() {
    let profiles = AgentProfilesConfig::default();
    let cli_statuses = BTreeMap::new();
    let fingerprint = |runtime: &WorkspaceAgentRuntime| {
        let context = SwitchContext {
            profiles: &profiles,
            cli_statuses: &cli_statuses,
            api_key_stored: None,
            now: std::time::SystemTime::now(),
        };
        let mut hasher = DefaultHasher::new();
        hash_workspace_remote_state(runtime, context, None, &mut hasher);
        hasher.finish()
    };
    let mut runtime = runtime(true);
    let before = fingerprint(&runtime);
    set_marked(&mut runtime, 1, true);
    assert_ne!(before, fingerprint(&runtime));
}
