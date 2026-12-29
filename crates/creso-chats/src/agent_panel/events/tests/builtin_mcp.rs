//! Requests of the built-in MCP server.

use crate::context::Clock;
use std::path::PathBuf;

use creso_agents::{
    AgentEvent, ApprovalMode, PermissionOption, PermissionOptionKind, PermissionRequest, ProviderId,
};

use crate::agent_panel::events::{Effect, reduce_agent_event};
use crate::agent_panel::state::AgentSessionState;
use creso_chats_client::mcp::{DelegationTools, SessionMcp};

#[test]
fn builtin_mcp_auto_approves_only_when_attached_and_prefers_allow_once() {
    let mut session = AgentSessionState::new(
        1,
        String::from("codex-1"),
        PathBuf::from("/repo"),
        ProviderId::Codex,
        None,
        None,
        String::from("Test"),
    );
    let req = PermissionRequest {
        request_id: String::from("r1"),
        title: String::from("Codex wants to call an MCP tool of cresoedit"),
        detail: String::new(),
        tool_name: Some(String::from("mcpServer/elicitation/request")),
        command: None,
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: Some(String::from("cresoedit")),
        options: vec![
            PermissionOption {
                option_id: String::from("always"),
                label: String::from("Always"),
                kind: PermissionOptionKind::AllowAlways,
            },
            PermissionOption {
                option_id: String::from("once"),
                label: String::from("Allow once"),
                kind: PermissionOptionKind::AllowOnce,
            },
        ],
    };
    let event = || AgentEvent::PermissionRequested {
        local_id: 1,
        request: req.clone(),
    };

    // Not attached: Ask mode must NOT auto-approve even if serverName is "cresoedit".
    assert!(matches!(
        reduce_agent_event(
            Some(&mut session),
            event(),
            ApprovalMode::Ask,
            None,
            Clock::system()
        ),
        Effect::WaitForApproval
    ));

    // Attached: Ask mode auto-approves with AllowOnce (not AllowAlways).
    session.set_mcp(SessionMcp {
        labels: Vec::new(),
        server_labels: Vec::new(),
        fingerprint: 1,
        builtin_attached: true,
        without_editor: false,
        delegate_wanted: false,
        delegation_tools: DelegationTools::Missing,
    });
    assert!(matches!(
        reduce_agent_event(
            Some(&mut session),
            event(),
            ApprovalMode::Ask,
            None, Clock::system()),
        Effect::Approve {
            request_id,
            option_id
        } if request_id == "r1" && option_id == "once"
    ));
}
