use std::path::PathBuf;
use std::time::Duration;

use creso_agents::delegation::{DelegationHost, Timer};
use creso_agents::{AgentHub, AgentProfilesConfig, AgentRunState, PermissionRequest, ProviderId};
use creso_core::agent_delegation::AgentDelegationSettings;

use super::{
    AgentRow, CliDelegationHost, CliSessionRecord, format_agents_summary, label_child_permission,
};

#[test]
fn labels_child_permission_request_once() {
    let req = PermissionRequest {
        request_id: String::from("r1"),
        title: String::from("Run cargo test"),
        detail: String::new(),
        tool_name: Some(String::from("run_command")),
        command: Some(String::from("cargo test")),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: Vec::new(),
    };
    let labeled = label_child_permission(req, "Codex · review");
    assert_eq!(labeled.title, "[Codex · review] Run cargo test");
    let double = label_child_permission(labeled, "Codex · review");
    assert_eq!(double.title, "[Codex · review] Run cargo test");
}

#[test]
fn formats_agents_summary_for_empty_and_active_runs() {
    let settings = AgentDelegationSettings::default();
    let empty = format_agents_summary(false, &[], &settings);
    assert!(empty.contains("Delegation: off"));
    assert!(empty.contains("no active subagents"));

    let rows = vec![AgentRow {
        local_id: 2,
        title: String::from("Review diff"),
        provider: ProviderId::Copilot,
        status: String::from("running"),
        read_only: true,
    }];
    let active = format_agents_summary(true, &rows, &settings);
    assert!(active.contains("Delegation: on"));
    assert!(active.contains("Review diff [Copilot] running (read-only)"));
}

#[test]
fn host_tracks_children_timers_and_cancels_cleanly() {
    let mut hub = AgentHub::new();
    let profiles = AgentProfilesConfig::default();
    let project = PathBuf::from("/tmp/creso-cli-delegation-test");
    let mut host = CliDelegationHost::new(
        &mut hub,
        project.clone(),
        &profiles,
        AgentDelegationSettings::default(),
    );

    host.register_session(CliSessionRecord::primary(
        1,
        ProviderId::Antigravity,
        None,
        project.clone(),
        true,
    ));
    host.register_session(CliSessionRecord {
        local_id: 2,
        chat_id: String::from("cli-child-2"),
        title: String::from("Explore"),
        hidden: true,
        provider: ProviderId::Copilot,
        profile_id: None,
        cwd: project,
        connected: true,
        run_state: AgentRunState::Working,
        turn_running: true,
        last_error: None,
        usage: creso_agents::UsageSnapshot::default(),
        messages: Vec::new(),
        permission: None,
        delegation: creso_agents::delegation::SessionDelegation::default(),
    });

    assert_eq!(host.active_children(), 1);
    assert_eq!(host.child_rows().len(), 1);
    host.set_timer(Timer::Run(99), Duration::ZERO);
    host.poll_timers();

    let stopped = host.cancel_all_children();
    assert_eq!(stopped, 1);
    assert_eq!(host.active_children(), 0);
    assert_eq!(host.child_rows(), Vec::new());
}

#[test]
fn child_events_route_into_delegation_end_to_end() {
    let mut hub = AgentHub::new();
    let profiles = AgentProfilesConfig::default();
    let project = PathBuf::from("/tmp/creso-cli-delegation-e2e");
    let mut host = CliDelegationHost::new(
        &mut hub,
        project.clone(),
        &profiles,
        AgentDelegationSettings::default(),
    );
    host.register_session(CliSessionRecord::primary(
        1,
        ProviderId::Claude,
        None,
        project.clone(),
        true,
    ));
    host.register_session(CliSessionRecord {
        local_id: 2,
        chat_id: String::from("cli-child-2"),
        title: String::from("Audit"),
        hidden: true,
        provider: ProviderId::Codex,
        profile_id: None,
        cwd: project,
        connected: false,
        run_state: AgentRunState::Connecting,
        turn_running: true,
        last_error: None,
        usage: creso_agents::UsageSnapshot::default(),
        messages: Vec::new(),
        permission: None,
        delegation: creso_agents::delegation::SessionDelegation::default(),
    });

    assert!(
        host.handle_child_event(&creso_agents::AgentEvent::Connected {
            local_id: 2,
            remote_session_id: String::from("child-remote-2"),
            account_label: None,
            models: Vec::new(),
            config_options: Vec::new(),
            supports_images: false,
            supports_steering: false,
            resume_failed: None,
        })
        .is_none()
    );
    assert!(
        host.sessions
            .iter()
            .find(|s| s.local_id == 2)
            .is_some_and(|s| s.connected)
    );

    assert!(
        host.handle_child_event(&creso_agents::AgentEvent::TextDelta {
            local_id: 2,
            delta: String::from("Found 0 issues."),
        })
        .is_none()
    );
    let perm = host.handle_child_event(&creso_agents::AgentEvent::PermissionRequested {
        local_id: 2,
        request: PermissionRequest {
            request_id: String::from("req-child"),
            title: String::from("Run cargo check"),
            detail: String::new(),
            tool_name: Some(String::from("bash")),
            command: Some(String::from("cargo check")),
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: None,
            options: Vec::new(),
        },
    });
    assert!(matches!(
        perm,
        Some(creso_agents::AgentEvent::PermissionRequested {
            local_id: 2,
            ref request
        }) if request.title == "[Codex · Audit] Run cargo check"
    ));

    assert!(
        host.handle_child_event(&creso_agents::AgentEvent::TurnCompleted {
            local_id: 2,
            stop_reason: Some(String::from("end_turn")),
        })
        .is_none()
    );
    let child = host.sessions.iter().find(|s| s.local_id == 2);
    assert!(child.is_some_and(|s| !s.turn_running && s.run_state == AgentRunState::Idle));
    assert_eq!(
        child
            .and_then(|s| s.messages.first())
            .map(|m| m.text.as_str()),
        Some("Found 0 issues.")
    );
}
