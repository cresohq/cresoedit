use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::path::PathBuf;

use creso_agents::{AgentProfilesConfig, ChatMessageRole, ProviderId};

use super::{MarkChange, set_marked};
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::StoreLoadState;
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

fn stored_mark(runtime: &WorkspaceAgentRuntime) -> Option<bool> {
    runtime.chat_store.chats.first().map(|chat| chat.marked)
}

#[test]
fn a_mark_is_stored_and_setting_it_again_changes_nothing() {
    let mut runtime = runtime(true);
    assert_eq!(set_marked(&mut runtime, 1, true), MarkChange::Stored);
    assert_eq!(stored_mark(&runtime), Some(true));
    assert_eq!(set_marked(&mut runtime, 1, true), MarkChange::None);
    assert_eq!(set_marked(&mut runtime, 1, false), MarkChange::Stored);
    assert_eq!(stored_mark(&runtime), Some(false));
    assert_eq!(set_marked(&mut runtime, 9, true), MarkChange::None);
}

#[test]
fn an_empty_chat_is_marked_without_being_stored() {
    let mut runtime = runtime(false);
    assert_eq!(set_marked(&mut runtime, 1, true), MarkChange::Session);
    assert_eq!(stored_mark(&runtime), None);
}

#[test]
fn the_open_chat_decides_when_the_store_differs() {
    let mut runtime = runtime(true);
    set_marked(&mut runtime, 1, true);
    if let Some(session) = runtime.session_mut(1) {
        session.marked = false;
    }
    assert!(runtime.reconcile_live_chat_titles());
    assert_eq!(stored_mark(&runtime), Some(false));
    assert!(runtime.session(1).is_some_and(|session| !session.marked));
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
