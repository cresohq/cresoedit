use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::sync_channel;

use creso_agents::creso_mcp::delegation::DelegationRequest;
use creso_agents::delegation::{DelegationBook, DelegationCall, DelegationHost as _, start};
use creso_agents::{
    AgentEvent, AgentHub, AgentProfilesConfig, LocalSessionId, PermissionOption,
    PermissionOptionKind, PermissionRequest, ProviderId,
};
use creso_core::agent_delegation::{AgentDelegationSettings, DelegationTarget};

use super::super::app::{AppAction, SessionMeta, TranscriptItem, TuiApp};
use super::{respond_permission, set_delegation, sync_subagents};
use crate::chat_settings::{ChatMode, ChatSettings};
use crate::delegation::{CliDelegationHost, CliSessionRecord};
use crate::prompts::PendingPrompt;

const PROJECT: &str = "/tmp/creso-cli-subagents";
const CHAT: LocalSessionId = 9000;

fn app() -> TuiApp {
    TuiApp::new(SessionMeta {
        provider: ProviderId::Codex,
        profile: String::from("Default"),
        model: None,
        cwd: String::from(PROJECT),
    })
}

/// Profiles whose Claude CLI is this test program, which starts everywhere and ends at once.
fn profiles() -> Result<AgentProfilesConfig, Box<dyn Error>> {
    let mut profiles = AgentProfilesConfig::default();
    profiles
        .custom_binaries
        .insert(ProviderId::Claude, std::env::current_exe()?);
    Ok(profiles)
}

fn host<'a>(hub: &'a mut AgentHub, profiles: &'a AgentProfilesConfig) -> CliDelegationHost<'a> {
    let settings = AgentDelegationSettings {
        enabled: true,
        max_parallel: 2,
        targets: vec![DelegationTarget::new("claude", None)],
        ..AgentDelegationSettings::default()
    };
    let project = PathBuf::from(PROJECT);
    let mut host = CliDelegationHost::new(hub, project.clone(), profiles, settings);
    host.register_session(CliSessionRecord::primary(
        CHAT,
        ProviderId::Codex,
        None,
        project,
        true,
    ));
    host.handle_primary_event(CHAT, &connected(CHAT));
    host
}

/// Starts a background run and returns its hidden session.
fn delegate(
    host: &mut CliDelegationHost<'_>,
    read_only: bool,
) -> Result<LocalSessionId, Box<dyn Error>> {
    let (reply, answer) = sync_channel(1);
    let request = DelegationRequest::parse(
        "delegate_task",
        &serde_json::json!({"task": "Audit the diff", "background": true, "read_only": read_only}),
    )?;
    let settings = host.settings.clone();
    start(
        host,
        DelegationCall {
            project: PathBuf::from(PROJECT),
            chat_id: String::from("cli-main"),
            request,
            settings,
            reply,
        },
    );
    let answer = answer.try_recv()??;
    assert_eq!(
        answer.get("status").and_then(|status| status.as_str()),
        Some("running"),
        "{answer}"
    );
    let child = host.sessions.last().ok_or("no session")?;
    assert!(
        child
            .pending_prompt
            .as_deref()
            .is_some_and(|prompt| prompt.contains("Audit the diff"))
    );
    Ok(child.local_id)
}

fn connected(local_id: LocalSessionId) -> AgentEvent {
    AgentEvent::Connected {
        local_id,
        remote_session_id: String::from("remote"),
        account_label: None,
        models: Vec::new(),
        config_options: Vec::new(),
        supports_images: false,
        supports_steering: false,
        resume_failed: None,
    }
}

fn asks(local_id: LocalSessionId, command: &str) -> AgentEvent {
    AgentEvent::PermissionRequested {
        local_id,
        request: PermissionRequest {
            request_id: String::from("1"),
            title: String::from(command),
            detail: String::new(),
            tool_name: Some(String::from("bash")),
            command: Some(String::from(command)),
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: None,
            options: vec![PermissionOption {
                option_id: String::from("allow"),
                label: String::from("Allow once"),
                kind: PermissionOptionKind::AllowOnce,
            }],
        },
    }
}

fn shown(app: &TuiApp) -> Option<&PermissionRequest> {
    match app.prompts.front() {
        Some(PendingPrompt::Permission(request)) => Some(request),
        _ => None,
    }
}

#[test]
fn every_subagent_that_asks_gets_an_answer() -> Result<(), Box<dyn Error>> {
    let (mut hub, profiles, mut app) = (AgentHub::new(), profiles()?, app());
    let mut host = host(&mut hub, &profiles);
    for command in ["touch one", "touch two"] {
        let child = delegate(&mut host, false)?;
        host.handle_child_event(&connected(child));
        host.handle_child_event(&asks(child, command));
        assert_eq!(sync_subagents(&mut app, &mut host, CHAT), Vec::new());
    }

    // The turn that started them ends while both still wait.
    let ended = AgentEvent::TurnCompleted {
        local_id: CHAT,
        stop_reason: None,
    };
    host.handle_primary_event(CHAT, &ended);
    app.handle_agent_event(&ended);
    for command in ["touch one", "touch two"] {
        sync_subagents(&mut app, &mut host, CHAT);
        let request = shown(&app).ok_or("nothing shown")?.clone();
        assert_eq!(request.command.as_deref(), Some(command));
        app.prompts.pop();
        respond_permission(
            &mut host,
            Path::new(PROJECT),
            CHAT,
            request.request_id,
            String::from("allow"),
        );
    }
    sync_subagents(&mut app, &mut host, CHAT);
    assert_eq!(shown(&app), None);
    assert!(host.sessions.iter().all(|s| s.permission.is_none()));
    Ok(())
}

#[test]
fn own_request_of_the_chat_does_not_hide_a_subagent_for_good() -> Result<(), Box<dyn Error>> {
    let (mut hub, profiles, mut app) = (AgentHub::new(), profiles()?, app());
    let mut host = host(&mut hub, &profiles);
    let own = asks(CHAT, "ls");
    host.handle_primary_event(CHAT, &own);
    app.handle_agent_event(&own);
    let child = delegate(&mut host, false)?;
    host.handle_child_event(&asks(child, "touch one"));
    sync_subagents(&mut app, &mut host, CHAT);
    assert_eq!(shown(&app).and_then(|r| r.command.as_deref()), Some("ls"));

    app.prompts.pop();
    respond_permission(
        &mut host,
        Path::new(PROJECT),
        CHAT,
        String::from("1"),
        String::from("allow"),
    );
    sync_subagents(&mut app, &mut host, CHAT);
    assert_eq!(
        shown(&app).and_then(|r| r.command.as_deref()),
        Some("touch one")
    );
    Ok(())
}

#[test]
fn skipping_permissions_never_covers_read_only_subagents() -> Result<(), Box<dyn Error>> {
    let (mut hub, profiles, mut app) = (AgentHub::new(), profiles()?, app());
    app.skip_permissions = true;
    let mut host = host(&mut hub, &profiles);
    let reader = delegate(&mut host, true)?;
    host.handle_child_event(&asks(reader, "touch one"));
    assert_eq!(sync_subagents(&mut app, &mut host, CHAT), Vec::new());
    assert!(shown(&app).is_some());
    host.cancel_all_children(CHAT);
    sync_subagents(&mut app, &mut host, CHAT);
    assert_eq!(shown(&app), None);

    let writer = delegate(&mut host, false)?;
    host.handle_child_event(&asks(writer, "touch two"));
    assert!(matches!(
        sync_subagents(&mut app, &mut host, CHAT).as_slice(),
        [AppAction::RespondPermission { option_id, .. }] if option_id == "allow"
    ));
    Ok(())
}

#[test]
fn cancelling_frees_the_slots() -> Result<(), Box<dyn Error>> {
    let (mut hub, profiles) = (AgentHub::new(), profiles()?);
    let mut host = host(&mut hub, &profiles);
    delegate(&mut host, true)?;
    delegate(&mut host, true)?;
    assert_eq!(host.book().map(DelegationBook::running), Some(2));
    assert_eq!(host.cancel_all_children(CHAT), 2);
    assert_eq!(host.book().map(DelegationBook::running), Some(0));
    delegate(&mut host, true)?;
    Ok(())
}

#[test]
fn delegation_only_turns_on_with_its_tools() -> Result<(), Box<dyn Error>> {
    let (mut hub, profiles, mut app) = (AgentHub::new(), profiles()?, app());
    let mut host = host(&mut hub, &profiles);
    set_delegation(&mut host, CHAT, true, false, &mut app);
    assert!(!app.delegation_enabled);
    assert!(
        !app.items
            .contains(&TranscriptItem::Notice(String::from("Delegation on.")))
    );
    set_delegation(&mut host, CHAT, true, true, &mut app);
    assert!(app.delegation_enabled);
    set_delegation(&mut host, CHAT, false, true, &mut app);
    assert!(!app.delegation_enabled);
    Ok(())
}

#[test]
fn subagents_follow_the_mode_of_the_chat_except_read_only_ones() -> Result<(), Box<dyn Error>> {
    let mut hub = AgentHub::new();
    let profiles = profiles()?;
    for (read_only, asks_user) in [(false, false), (true, true)] {
        let mut host = host(&mut hub, &profiles);
        let mut app = app();
        app.settings = ChatSettings::new(ProviderId::Codex, ChatMode::FullAuto, None);
        host.set_approval(app.settings.subagent_approval());
        let child = delegate(&mut host, read_only)?;
        host.handle_child_event(&connected(child));
        host.handle_child_event(&asks(child, "rm -rf target"));
        let actions = sync_subagents(&mut app, &mut host, CHAT);
        assert_eq!(shown(&app).is_some(), asks_user, "read-only: {read_only}");
        assert_eq!(actions.is_empty(), asks_user, "read-only: {read_only}");
    }
    hub.shutdown_all();
    Ok(())
}
