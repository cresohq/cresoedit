use creso_agents::{
    AgentEvent, AgentPlan, PermissionOption, PermissionOptionKind, PermissionRequest, PlanDecision,
    ProviderId, ToolCallInfo, ToolCallStatus,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::app::{AppAction, SessionMeta, TranscriptItem, TuiApp};
use super::render::render;

fn test_app() -> TuiApp {
    TuiApp::new(SessionMeta {
        provider: ProviderId::Antigravity,
        profile: String::from("Default"),
        model: String::from("default"),
        cwd: String::from("/tmp/project"),
    })
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn sample_perm(id: &str, title: &str) -> PermissionRequest {
    PermissionRequest {
        request_id: String::from(id),
        title: String::from(title),
        detail: String::from("details"),
        tool_name: Some(String::from("run_command")),
        command: Some(String::from("ls -la")),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![
            PermissionOption {
                option_id: String::from("allow_once"),
                label: String::from("Allow once"),
                kind: PermissionOptionKind::AllowOnce,
            },
            PermissionOption {
                option_id: String::from("reject_once"),
                label: String::from("Reject"),
                kind: PermissionOptionKind::RejectOnce,
            },
        ],
    }
}

#[test]
fn streams_assistant_text_and_updates_tool_in_place() {
    let mut app = test_app();
    app.handle_agent_event(&AgentEvent::ToolCallUpdated {
        local_id: 1,
        tool_call: ToolCallInfo {
            call_id: String::from("t1"),
            name: String::from("read_file"),
            summary: String::from("Reading Cargo.toml"),
            status: ToolCallStatus::Running,
            ..ToolCallInfo::default()
        },
    });
    app.handle_agent_event(&AgentEvent::ToolCallUpdated {
        local_id: 1,
        tool_call: ToolCallInfo {
            call_id: String::from("t1"),
            name: String::new(),
            summary: String::new(),
            status: ToolCallStatus::Completed,
            ..ToolCallInfo::default()
        },
    });
    app.handle_agent_event(&AgentEvent::TextDelta {
        local_id: 1,
        delta: String::from("Hello "),
    });
    app.handle_agent_event(&AgentEvent::TextDelta {
        local_id: 1,
        delta: String::from("world"),
    });

    assert_eq!(app.items.len(), 2);
    assert_eq!(
        app.items.first(),
        Some(&TranscriptItem::Tool {
            call_id: String::from("t1"),
            label: String::from("Reading Cargo.toml"),
            status: ToolCallStatus::Completed,
        })
    );
    assert_eq!(
        app.items.get(1),
        Some(&TranscriptItem::Assistant(String::from("Hello world")))
    );
}

#[test]
fn composer_sends_multiline_prompt_and_supports_history() {
    let mut app = test_app();
    for ch in "hi".chars() {
        let _ = app.handle_key(key(KeyCode::Char(ch)));
    }
    let _ = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
    let _ = app.handle_key(key(KeyCode::Char('!')));
    let actions = app.handle_key(key(KeyCode::Enter));
    assert_eq!(actions, vec![AppAction::SendPrompt(String::from("hi\n!"))]);
    assert_eq!(app.composer, "");

    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer, "hi\n!");
}

#[test]
fn permission_overlay_queues_and_renders_queued_badge() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = test_app();
    app.handle_agent_event(&AgentEvent::PermissionRequested {
        local_id: 1,
        request: sample_perm("p1", "First cmd"),
    });
    app.handle_agent_event(&AgentEvent::PermissionRequested {
        local_id: 1,
        request: sample_perm("p2", "Second cmd"),
    });

    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|frame| render(frame, &app))?;
    let buffer = terminal.backend().buffer();
    let rendered: String = buffer
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(rendered.contains("First cmd"));
    assert!(rendered.contains("+1 queued"));
    assert!(!rendered.contains("Second cmd"));

    let actions = app.handle_key(key(KeyCode::Char('1')));
    assert_eq!(
        actions,
        vec![AppAction::RespondPermission {
            request_id: String::from("p1"),
            option_id: String::from("allow_once"),
        }]
    );
    assert_eq!(app.prompts.waiting(), 0);
    Ok(())
}

#[test]
fn plan_overlay_accept_triggers_continue_when_idle() {
    let mut app = test_app();
    app.handle_agent_event(&AgentEvent::PlanRequested {
        local_id: 1,
        plan: AgentPlan {
            request_id: String::from("plan-1"),
            tool_call_id: String::from("tc-1"),
            name: Some(String::from("Refactor")),
            overview: None,
            plan_markdown: String::from("1. Do work"),
            todos: Vec::new(),
            phases: Vec::new(),
            decision: PlanDecision::Pending,
        },
    });
    let actions = app.handle_key(key(KeyCode::Char('y')));
    assert_eq!(actions.len(), 2);
    assert!(matches!(
        actions.first(),
        Some(AppAction::RespondPlan { accepted: true, .. })
    ));
    assert!(matches!(actions.get(1), Some(AppAction::SendPrompt(_))));
}

#[test]
fn slash_popup_matches_and_tab_completes() {
    let mut app = test_app();
    for ch in "/th".chars() {
        let _ = app.handle_key(key(KeyCode::Char(ch)));
    }
    let matches = app.matching_slash_commands();
    assert_eq!(matches.len(), 1);
    let _ = app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.composer, "/thinking");
}
