//! The Companion shows one permission control for Claude chats instead of Claude's own mode.

use std::path::PathBuf;
use std::time::SystemTime;

use creso_agents::claude_mode::PERMISSION_OPTION_ID;
use creso_agents::{ApprovalMode, ConfigOption, ConfigOptionChoice, ProviderId};

use super::{AgentSessionState, session_to_chat_detail};
use crate::agent_registry::preferences::approval::plan_exit_mode;

fn session(provider: ProviderId, mode: &str) -> AgentSessionState {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/workspace"),
        provider,
        None,
        None,
        "New chat".into(),
    );
    session.config_options = vec![ConfigOption {
        id: String::from("mode"),
        category: Some(String::from("mode")),
        label: String::from("Mode"),
        current_value: mode.to_owned(),
        choices: ["default", "plan", "auto", "bypassPermissions"]
            .into_iter()
            .map(|value| ConfigOptionChoice {
                value: value.to_owned(),
                label: value.to_owned(),
            })
            .collect(),
    }]
    .into();
    session
}

fn option_ids(provider: ProviderId, mode: &str, approval: ApprovalMode) -> Vec<(String, String)> {
    let session = session(provider, mode);
    session_to_chat_detail("workspace", &session, 0, Some(approval), SystemTime::now())
        .config_options
        .into_iter()
        .map(|opt| (opt.id, opt.current_value))
        .collect()
}

#[test]
fn temporary_approvals_are_visible_without_changing_the_permission_control() {
    let mut chat = session(ProviderId::Claude, "default");
    chat.approval = Some(ApprovalMode::Ask);
    chat.unasked = Some(creso_chats_client::chat::Unasked::default());
    let mode = super::shown_approval_mode(
        &chat,
        &mut None,
        &chat.cwd,
        &super::AgentProfilesConfig::default(),
    );
    assert_eq!(mode, Some(ApprovalMode::Ask));
    let detail = session_to_chat_detail("workspace", &chat, 0, mode, SystemTime::now());
    assert!(
        detail
            .summary
            .provider_label
            .contains("--dangerously-skip-permissions")
    );
}

#[test]
fn claude_chats_show_one_permission_control() {
    assert_eq!(
        option_ids(ProviderId::Claude, "auto", ApprovalMode::Ask),
        [(PERMISSION_OPTION_ID.to_owned(), String::from("ask"))]
    );
    assert_eq!(
        option_ids(ProviderId::Claude, "plan", ApprovalMode::AutoApprove),
        [(PERMISSION_OPTION_ID.to_owned(), String::from("plan"))]
    );
    // Other agents keep their own mode option.
    assert_eq!(
        option_ids(ProviderId::Cursor, "plan", ApprovalMode::Ask),
        [(String::from("mode"), String::from("plan"))]
    );
}

#[test]
fn leaving_plan_returns_to_the_approval_mode() {
    let planning = session(ProviderId::Claude, "plan");
    assert_eq!(
        plan_exit_mode(&planning, ApprovalMode::Ask),
        Some("default")
    );
    assert_eq!(
        plan_exit_mode(&planning, ApprovalMode::AutoApprove),
        Some("bypassPermissions")
    );
    let working = session(ProviderId::Claude, "default");
    assert_eq!(plan_exit_mode(&working, ApprovalMode::Auto), None);
    let cursor = session(ProviderId::Cursor, "plan");
    assert_eq!(plan_exit_mode(&cursor, ApprovalMode::Ask), None);
}
