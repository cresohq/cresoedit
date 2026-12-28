use std::path::PathBuf;
use std::time::Duration;

use creso_agents::delegation::{DelegationHost, Timer};
use creso_agents::{AgentHub, AgentProfilesConfig, AgentRunState, PermissionRequest, ProviderId};
use creso_core::agent_delegation::AgentDelegationSettings;

use super::{AgentRow, CliDelegationHost, CliSessionRecord, format_agents_summary};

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
        pending_prompt: None,
    });

    assert_eq!(host.active_children(), 1);
    assert_eq!(host.child_rows().len(), 1);
    host.set_timer(Timer::Run(99), Duration::ZERO);
    host.poll_timers();

    let stopped = host.cancel_all_children(1);
    assert_eq!(stopped, 1);
    assert_eq!(host.active_children(), 0);
    assert_eq!(host.child_rows(), Vec::new());
}

fn sample_connected(local_id: u64, remote: &str) -> creso_agents::AgentEvent {
    creso_agents::AgentEvent::Connected {
        local_id,
        remote_session_id: String::from(remote),
        account_label: None,
        models: Vec::new(),
        config_options: Vec::new(),
        supports_images: false,
        supports_steering: false,
        resume_failed: None,
    }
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
    host.handle_primary_event(1, &sample_connected(1, "main-1"));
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
        pending_prompt: Some(String::from("Audit the diff")),
    });

    assert!(
        host.handle_child_event(&sample_connected(2, "child-remote-2"))
            .is_none()
    );
    assert!(
        host.sessions
            .iter()
            .find(|s| s.local_id == 2)
            .is_some_and(|s| s.connected && s.pending_prompt.is_none())
    );

    assert!(
        host.handle_child_event(&creso_agents::AgentEvent::TextDelta {
            local_id: 2,
            delta: String::from("Found 0 issues."),
        })
        .is_none()
    );
    let _perm = host.handle_child_event(&creso_agents::AgentEvent::PermissionRequested {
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
    assert_eq!(host.cancel_all_children(1), 1);
}

#[test]
fn start_and_cancel_free_delegation_book_slot() {
    let mut hub = AgentHub::new();
    let profiles = AgentProfilesConfig::default();
    let project = PathBuf::from("/tmp/creso-cli-delegation-slot");
    let mut settings = AgentDelegationSettings {
        enabled: true,
        max_parallel: 1,
        ..AgentDelegationSettings::default()
    };
    settings
        .targets
        .push(creso_core::agent_delegation::DelegationTarget::new(
            "codex", None,
        ));
    let mut host = CliDelegationHost::new(&mut hub, project.clone(), &profiles, settings.clone());
    host.register_session(CliSessionRecord::primary(
        1,
        ProviderId::Claude,
        None,
        project.clone(),
        true,
    ));
    host.handle_primary_event(1, &sample_connected(1, "main-1"));
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    if let Ok(req) = creso_agents::creso_mcp::delegation::DelegationRequest::parse(
        "delegate_task",
        &serde_json::json!({"task": "Audit the diff"}),
    ) {
        creso_agents::delegation::start(
            &mut host,
            creso_agents::delegation::DelegationCall {
                project,
                chat_id: String::from("cli-main"),
                request: req,
                settings,
                reply: tx,
            },
        );
    }
    let _ = host.cancel_all_children(1);
    assert_eq!(host.active_children(), 0);
}
