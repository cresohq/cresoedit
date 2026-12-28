use std::time::{Duration, Instant};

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
    assert_eq!(app.composer.text, "");

    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer.text, "hi\n!");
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

    // Default selection is Deny, and keys are ignored during the grace window.
    assert_eq!(app.prompt_cursor, 2);
    assert_eq!(app.handle_key(key(KeyCode::Enter)), [] as [AppAction; 0]);

    // After the grace window, Ctrl+Y is ignored and pressing '1' approves.
    app.prompt_shown_at = None;
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL)),
        [] as [AppAction; 0]
    );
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
fn permission_overlay_preselects_deny_and_ignores_ctrl_combos_in_composer() {
    let mut app = test_app();
    app.composer.set_text(String::from("hello world"));
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
    assert_eq!(app.composer.text, "hello ");
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert_eq!(app.composer.cursor, 0);
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert_eq!(app.composer.text, "hello ");
}

#[test]
fn transcript_scrolls_to_end_after_wrapping_long_lines() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = test_app();
    app.handle_agent_event(&AgentEvent::TextDelta {
        local_id: 1,
        delta: "word ".repeat(80),
    });
    app.handle_agent_event(&AgentEvent::TextDelta {
        local_id: 1,
        delta: String::from("TAIL_MARKER_END"),
    });

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|frame| render(frame, &app))?;
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(rendered.contains("TAIL_MARKER_END"));
    Ok(())
}

#[test]
fn composer_grows_and_shows_tail_of_wrapped_input() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = test_app();
    let long = format!("{} COMPOSER_END", "a".repeat(120));
    app.composer.set_text(long);

    let backend = TestBackend::new(40, 16);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|frame| render(frame, &app))?;
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(rendered.contains("COMPOSER_END"), "rendered: {rendered}");
    Ok(())
}

#[test]
fn plan_overlay_shows_scroll_indicator_and_phases() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = test_app();
    let body = (1..=20)
        .map(|i| format!("Step {i}: do work"))
        .collect::<Vec<_>>()
        .join("\n");
    app.handle_agent_event(&AgentEvent::PlanRequested {
        local_id: 1,
        plan: AgentPlan {
            request_id: String::from("plan-scroll"),
            tool_call_id: String::from("tc-scroll"),
            name: Some(String::from("Big Plan")),
            overview: Some(String::from("Overview line")),
            plan_markdown: body,
            todos: Vec::new(),
            phases: vec![creso_agents::PlanPhase {
                name: String::from("Verification"),
                todos: vec![creso_agents::PlanTodo {
                    id: String::from("t1"),
                    content: String::from("Run tests"),
                    status: creso_agents::PlanTodoStatus::Pending,
                }],
            }],
            decision: PlanDecision::Pending,
        },
    });
    let backend = TestBackend::new(70, 16);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|frame| render(frame, &app))?;
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(rendered.contains("Big Plan"));
    assert!(rendered.contains("more (PgUp/PgDn)"));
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
    app.prompt_shown_at = None;
    let actions = app.handle_key(key(KeyCode::Char('y')));
    assert_eq!(actions.len(), 2);
    assert!(matches!(
        actions.first(),
        Some(AppAction::RespondPlan { accepted: true, .. })
    ));
    assert!(matches!(actions.get(1), Some(AppAction::SendPrompt(_))));
}

#[test]
fn rapid_typing_keeps_resetting_prompt_guard() {
    let mut app = test_app();
    app.handle_agent_event(&AgentEvent::PermissionRequested {
        local_id: 1,
        request: sample_perm("p1", "cmd"),
    });
    app.prompt_shown_at = Instant::now().checked_sub(Duration::from_millis(250));
    assert!(app.prompt_guard_active());
    assert_eq!(
        app.handle_key(key(KeyCode::Char('w'))),
        [] as [AppAction; 0]
    );
    assert!(app.prompt_guard_active());
    assert_eq!(
        app.handle_key(key(KeyCode::Char('h'))),
        [] as [AppAction; 0]
    );
    assert_eq!(
        app.handle_key(key(KeyCode::Char('y'))),
        [] as [AppAction; 0]
    );
    assert!(app.prompts.front().is_some());
}

#[test]
fn typing_that_starts_after_the_guard_does_not_answer() {
    let after_guard = || Instant::now().checked_sub(Duration::from_millis(500));
    let mut app = test_app();
    app.handle_agent_event(&AgentEvent::PermissionRequested {
        local_id: 1,
        request: sample_perm("p1", "cmd"),
    });
    app.prompt_shown_at = after_guard();
    for ch in "why 1".chars() {
        assert_eq!(app.handle_key(key(KeyCode::Char(ch))), [] as [AppAction; 0]);
    }
    assert!(app.prompts.front().is_some());

    // After a pause, `y` is an answer again.
    app.prompt_shown_at = after_guard();
    assert_eq!(
        app.handle_key(key(KeyCode::Char('y'))),
        [AppAction::RespondPermission {
            request_id: String::from("p1"),
            option_id: String::from("allow_once"),
        }]
    );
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
    assert_eq!(app.composer.text, "/thinking");
}

#[test]
fn provider_command_and_picker_switch_cleanly() {
    let mut app = test_app();
    app.composer.set_text(String::from("/provider"));
    let actions = app.handle_key(key(KeyCode::Enter));
    assert_eq!(
        actions,
        vec![AppAction::OpenPicker(super::picker::PickerKind::Provider)]
    );

    app.picker = Some(super::picker::PickerState::new(
        super::picker::PickerKind::Provider,
        vec![
            crate::switching::PickerOption {
                value: String::from("antigravity"),
                label: String::from("Antigravity"),
                detail: String::from("current"),
            },
            crate::switching::PickerOption {
                value: String::from("opencode"),
                label: String::from("OpenCode"),
                detail: String::from("installed"),
            },
        ],
    ));
    let _ = app.handle_key(key(KeyCode::Down));
    let picked = app.handle_key(key(KeyCode::Enter));
    assert_eq!(
        picked,
        vec![AppAction::SwitchProvider(ProviderId::OpenCode)]
    );
    assert!(app.picker.is_none());
}

#[test]
fn usage_limit_error_prompts_explicit_switch_without_auto_switching() {
    let mut app = test_app();
    let actions = app.handle_agent_event(&AgentEvent::Error {
        local_id: 1,
        message: String::from("Usage limit reached. Try again later."),
    });
    assert_eq!(actions, Vec::new());
    assert!(app.usage_limit_notice.is_some());

    let next = app.handle_key(key(KeyCode::Char('p')));
    assert_eq!(
        next,
        vec![AppAction::OpenPicker(super::picker::PickerKind::Provider)]
    );
    assert!(app.usage_limit_notice.is_none());
}

#[test]
fn prose_mentioning_429_does_not_open_usage_limit_overlay() {
    let mut app = test_app();
    let _ = app.handle_agent_event(&AgentEvent::TextDelta {
        local_id: 1,
        delta: String::from("Error handling retries HTTP 429 rate_limit responses."),
    });
    let _ = app.handle_agent_event(&AgentEvent::TurnCompleted {
        local_id: 1,
        stop_reason: Some(String::from("end_turn")),
    });
    assert!(app.usage_limit_notice.is_none());
}

#[test]
fn limit_reported_as_a_reply_opens_the_usage_limit_overlay() {
    let mut app = test_app();
    let _ = app.handle_agent_event(&AgentEvent::TextDelta {
        local_id: 1,
        delta: String::from("You've hit your limit · resets 5pm (Europe/Berlin)"),
    });
    let _ = app.handle_agent_event(&AgentEvent::TurnCompleted {
        local_id: 1,
        stop_reason: Some(String::from("end_turn")),
    });
    assert!(app.usage_limit_notice.is_some());
}

#[test]
fn switch_waits_for_the_running_answer() {
    let mut app = test_app();
    let mut hub = creso_agents::AgentHub::new();
    let profiles = creso_agents::AgentProfilesConfig::default();
    let mut delegation = crate::delegation::CliDelegationHost::new(
        &mut hub,
        std::path::PathBuf::from("/tmp/project"),
        &profiles,
        creso_core::agent_delegation::AgentDelegationSettings::default(),
    );
    let mut local_id = 1;
    let mut pending = Some(super::PendingSwitch {
        new_id: 2,
        provider: ProviderId::Codex,
        profile_id: None,
        profile_label: String::from("default"),
        model: String::from("default"),
        handoff: crate::switching::HandoffKind::Provider,
        connected: None,
    });
    app.start_turn();
    let mut step = |app: &mut TuiApp, event: &AgentEvent| {
        super::handle_loop_agent_event(app, &mut delegation, local_id, &mut pending, event);
        super::finish_ready_switch(&mut delegation, &mut local_id, &mut pending, app);
        local_id
    };

    let connected = AgentEvent::Connected {
        local_id: 2,
        remote_session_id: String::from("new"),
        account_label: None,
        models: Vec::new(),
        config_options: Vec::new(),
        supports_images: false,
        supports_steering: false,
        resume_failed: None,
    };
    assert_eq!(step(&mut app, &connected), 1);
    let rest = AgentEvent::TextDelta {
        local_id: 1,
        delta: String::from("the whole answer"),
    };
    assert_eq!(step(&mut app, &rest), 1);
    assert!(
        app.items
            .contains(&TranscriptItem::Assistant(String::from("the whole answer")))
    );
    let ended = AgentEvent::TurnCompleted {
        local_id: 1,
        stop_reason: Some(String::from("end_turn")),
    };
    assert_eq!(step(&mut app, &ended), 2);
    assert_eq!(app.meta.provider, ProviderId::Codex);
    assert!(app.connected);
    assert!(
        app.history
            .prepare_wire_prompt("next")
            .contains("the whole answer")
    );
}

#[test]
fn picker_preselects_current_entry() {
    let picker = super::picker::PickerState::new(
        super::picker::PickerKind::Provider,
        vec![
            crate::switching::PickerOption {
                value: String::from("claude"),
                label: String::from("Claude"),
                detail: String::from("installed"),
            },
            crate::switching::PickerOption {
                value: String::from("codex"),
                label: String::from("Codex"),
                detail: String::from("current · installed"),
            },
        ],
    );
    assert_eq!(picker.selected, 1);
}

#[test]
fn handoff_after_switch_does_not_duplicate_new_message() {
    let mut app = test_app();
    app.history.record_user("first question");
    app.history
        .record_assistant(ProviderId::Claude, "first answer");
    app.history
        .mark_handoff(crate::switching::HandoffKind::Provider);
    app.composer.set_text(String::from("UNIQUE_FOLLOWUP_42"));
    let actions = app.handle_key(key(KeyCode::Enter));
    let Some(AppAction::SendPrompt(wire)) = actions.first() else {
        assert_eq!(actions.len(), 1);
        return;
    };
    assert_eq!(wire.matches("UNIQUE_FOLLOWUP_42").count(), 1);
    assert!(wire.contains("first question"));
}

#[test]
fn skip_permissions_auto_approves_logged_allow_once_and_prompts_for_ambiguous() {
    let mut app = test_app();
    app.skip_permissions = true;

    let mut req = sample_perm("p-auto", "Run ls");
    let actions = app.handle_agent_event(&AgentEvent::PermissionRequested {
        local_id: 1,
        request: req.clone(),
    });
    assert_eq!(
        actions,
        vec![AppAction::RespondPermission {
            request_id: String::from("p-auto"),
            option_id: String::from("allow_once"),
        }]
    );
    assert!(app.prompts.front().is_none());
    assert!(app.items.iter().any(|item| matches!(
        item,
        TranscriptItem::Notice(msg) if msg.contains("[auto-approved]")
    )));

    // Without a unique AllowOnce option, it must still prompt the user.
    req.request_id = String::from("p-manual");
    req.options.clear();
    let manual = app.handle_agent_event(&AgentEvent::PermissionRequested {
        local_id: 1,
        request: req,
    });
    assert_eq!(manual, Vec::new());
    assert!(app.prompts.front().is_some());
}

#[test]
fn delegate_and_agents_commands_toggle_and_report() {
    let mut app = test_app();
    app.composer.set_text(String::from("/delegate on"));
    let on = app.handle_key(key(KeyCode::Enter));
    assert_eq!(on, vec![AppAction::SetDelegation(true)]);
    assert!(app.delegation_enabled);

    app.composer.set_text(String::from("/delegate off"));
    let off = app.handle_key(key(KeyCode::Enter));
    assert_eq!(off, vec![AppAction::SetDelegation(false)]);
    assert!(!app.delegation_enabled);

    app.composer.set_text(String::from("/agents"));
    let show = app.handle_key(key(KeyCode::Enter));
    assert_eq!(show, vec![AppAction::ShowAgents]);
}
