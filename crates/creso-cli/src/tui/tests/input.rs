//! Typing: which key does what, and what a submitted text runs.

use creso_agents::{
    AgentCommand, AgentEvent, ApprovalMode, ConfigOption, ConfigOptionChoice, ModelInfo, ProviderId,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::super::app::{AppAction, SessionMeta, TranscriptItem, TuiApp};
use super::super::picker::PickerKind;
use super::super::render::render;
use super::{key, sample_perm};
use crate::chat_settings::{ChatMode, ChatSettings, SettingChange};
use crate::switching::PickerOption;

fn app(provider: ProviderId) -> TuiApp {
    TuiApp::new(SessionMeta {
        provider,
        profile: String::from("Default"),
        model: None,
        cwd: String::from("/tmp/project"),
    })
}

fn option(id: &str, current: &str, values: &[&str]) -> ConfigOption {
    ConfigOption {
        id: id.to_owned(),
        category: Some(String::from(if id == "reasoning_effort" {
            "thought_level"
        } else {
            id
        })),
        label: id.to_owned(),
        current_value: current.to_owned(),
        choices: values
            .iter()
            .map(|value| ConfigOptionChoice {
                value: (*value).to_owned(),
                label: (*value).to_owned(),
            })
            .collect(),
    }
}

fn connected(models: &[(&str, &str)], config_options: Vec<ConfigOption>) -> AgentEvent {
    AgentEvent::Connected {
        local_id: 1,
        remote_session_id: String::from("s"),
        account_label: None,
        models: models
            .iter()
            .map(|(id, name)| ModelInfo {
                id: (*id).to_owned(),
                display_name: (*name).to_owned(),
                description: None,
                is_default: false,
                efforts: Vec::new(),
                default_effort: None,
            })
            .collect(),
        config_options,
        supports_images: false,
        supports_steering: false,
        resume_failed: None,
    }
}

fn codex() -> TuiApp {
    let mut app = app(ProviderId::Codex);
    app.choices.providers = ["claude", "codex"]
        .iter()
        .map(|id| PickerOption {
            value: (*id).to_owned(),
            label: (*id).to_owned(),
            detail: String::from("installed"),
        })
        .collect();
    app.handle_agent_event(&connected(
        &[("gpt-a", "GPT A"), ("gpt-b", "GPT B")],
        vec![
            option("model", "gpt-a", &["gpt-a", "gpt-b"]),
            option("reasoning_effort", "medium", &["low", "medium", "high"]),
        ],
    ));
    app
}

fn claude(mode: &str) -> TuiApp {
    let mut app = app(ProviderId::Claude);
    app.handle_agent_event(&connected(&[], vec![claude_mode(mode)]));
    app
}

fn claude_mode(current: &str) -> ConfigOption {
    option("mode", current, &["default", "auto", "plan"])
}

fn typed(app: &mut TuiApp, text: &str) -> Vec<AppAction> {
    text.chars()
        .flat_map(|ch| app.handle_key(key(KeyCode::Char(ch))))
        .collect()
}

/// Types `text` and presses Enter.
fn entered(app: &mut TuiApp, text: &str) -> Vec<AppAction> {
    app.composer.set_text(String::new());
    let mut actions = typed(app, text);
    actions.extend(app.handle_key(key(KeyCode::Enter)));
    actions
}

fn shift_tab(app: &mut TuiApp) -> Vec<AppAction> {
    app.handle_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT))
}

fn last_line(app: &TuiApp) -> &str {
    match app.items.last() {
        Some(TranscriptItem::Notice(text) | TranscriptItem::Error(text)) => text,
        _ => "",
    }
}

fn change(id: &str, value: &str) -> SettingChange {
    SettingChange::Option {
        id: id.to_owned(),
        value: value.to_owned(),
    }
}

fn screen(app: &mut TuiApp, width: u16, height: u16) -> Result<Vec<String>, std::io::Error> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).map_err(io_error)?;
    terminal
        .draw(|frame| render(frame, app))
        .map_err(io_error)?;
    let buffer = terminal.backend().buffer();
    let symbols: Vec<&str> = buffer
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    Ok(symbols
        .chunks(usize::from(width))
        .map(<[&str]>::concat)
        .collect())
}

fn io_error(err: impl std::fmt::Debug) -> std::io::Error {
    std::io::Error::other(format!("{err:?}"))
}

#[test]
fn settings_are_never_sent_as_a_message() {
    let mut app = codex();
    assert_eq!(
        entered(&mut app, "/effort high"),
        [AppAction::ChangeSettings(vec![change(
            "reasoning_effort",
            "high"
        )])]
    );
    assert_eq!(
        entered(&mut app, "/effort"),
        [AppAction::OpenPicker(PickerKind::Effort)]
    );
    assert_eq!(
        entered(&mut app, "/mode"),
        [AppAction::OpenPicker(PickerKind::Mode)]
    );
    assert_eq!(
        entered(&mut app, "/mode auto"),
        [AppAction::ChangeSettings(vec![SettingChange::Approval(
            ApprovalMode::Auto
        )])]
    );
    for text in ["/effort extreme", "/mode plan", "/mode wild", "/plan"] {
        assert_eq!(entered(&mut app, text), [], "{text}");
        assert!(last_line(&app).len() > 10, "{text}: {}", last_line(&app));
    }
}

#[test]
fn a_partly_typed_command_runs_nothing() {
    let mut app = codex();
    for text in ["/c", "/", "/models", "/models gpt-b"] {
        assert_eq!(entered(&mut app, text), [], "{text}");
        assert!(last_line(&app).starts_with("Unknown command"), "{text}");
        assert_eq!(app.composer.text, text, "the text can be corrected");
    }
    let path = "/tmp/file is broken";
    assert_eq!(
        entered(&mut app, path),
        [AppAction::SendPrompt(path.to_owned())]
    );
    let escaped = " /models";
    assert_eq!(
        entered(&mut app, escaped),
        [AppAction::SendPrompt(escaped.to_owned())]
    );
}

#[test]
fn enter_runs_the_highlighted_entry() {
    let mut app = codex();
    typed(&mut app, "/");
    let _ = app.handle_key(key(KeyCode::Down));
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(
        app.handle_key(key(KeyCode::Enter)),
        [AppAction::OpenPicker(PickerKind::Effort)]
    );
    assert_eq!(app.composer.text, "");

    typed(&mut app, "/provider co");
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(
        app.handle_key(key(KeyCode::Enter)),
        [AppAction::SwitchProvider(ProviderId::Codex)]
    );

    // A complete command runs as typed, although the list starts with another one.
    assert_eq!(
        entered(&mut app, "/mode"),
        [AppAction::OpenPicker(PickerKind::Mode)]
    );
}

#[test]
fn tab_completes_without_running() {
    let mut app = codex();
    typed(&mut app, "/mod");
    assert_eq!(app.handle_key(key(KeyCode::Tab)), []);
    assert_eq!(app.composer.text, "/mode ");
    typed(&mut app, "f");
    assert_eq!(app.handle_key(key(KeyCode::Tab)), []);
    assert_eq!(app.composer.text, "/mode full-auto");
    assert_eq!(app.settings.mode(), ChatMode::Ask);
}

#[test]
fn escape_closes_the_list_until_the_text_changes() {
    let mut app = codex();
    typed(&mut app, "/mo");
    let _ = app.handle_key(key(KeyCode::Esc));
    assert!(app.suggest.list.is_empty());
    typed(&mut app, "d");
    assert!(!app.suggest.list.is_empty());
}

#[test]
fn the_agents_commands_go_to_the_agent_and_follow_a_switch() {
    let mut app = codex();
    app.handle_agent_event(&AgentEvent::CommandsUpdated {
        local_id: 1,
        commands: vec![AgentCommand {
            name: String::from("review"),
            description: String::from("Review the diff"),
            input_hint: None,
        }]
        .into(),
    });
    app.history.record_user("before");
    app.history
        .mark_handoff(crate::switching::HandoffKind::Provider);
    // The history of the last session would hide the command from the agent.
    assert_eq!(
        entered(&mut app, "/review all"),
        [AppAction::SendPrompt(String::from("/review all"))]
    );
    let next = entered(&mut app, "next");
    assert!(
        matches!(next.as_slice(), [AppAction::SendPrompt(text)] if text.contains("before")),
        "{next:?}"
    );

    app.reset_for_switch(ProviderId::Claude, String::from("Default"), None);
    app.handle_agent_event(&connected(&[], vec![claude_mode("default")]));
    assert_eq!(entered(&mut app, "/review"), []);
}

#[test]
fn up_and_down_move_the_cursor_before_the_history() {
    let mut app = codex();
    entered(&mut app, "earlier");
    app.composer.set_text(String::from("first line\nab"));
    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer.text, "first line\nab");
    assert_eq!(app.composer.cursor, 2, "the column stays");
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.composer.cursor, "first line\nab".len());
    let _ = app.handle_key(key(KeyCode::Up));
    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer.text, "earlier");
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.composer.text, "first line\nab");
}

#[test]
fn an_earlier_command_does_not_catch_the_arrow_keys() {
    let mut app = codex();
    entered(&mut app, "question");
    entered(&mut app, "/mode ask");
    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer.text, "/mode ask");
    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer.text, "question");
    let _ = app.handle_key(key(KeyCode::Down));
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.composer.text, "");
}

#[test]
fn shift_tab_goes_to_the_next_mode() {
    let mut app = claude("default");
    shift_tab(&mut app);
    assert_eq!(app.settings.mode(), ChatMode::Auto);
    shift_tab(&mut app);
    assert_eq!(app.settings.pending_mode(), Some(ChatMode::Plan));
    app.handle_agent_event(&AgentEvent::ConfigOptionsUpdated {
        local_id: 1,
        options: vec![claude_mode("plan")],
    });
    assert_eq!(app.settings.mode(), ChatMode::Plan);
    shift_tab(&mut app);
    app.handle_agent_event(&AgentEvent::ConfigOptionsUpdated {
        local_id: 1,
        options: vec![claude_mode("default")],
    });
    assert_eq!(app.settings.mode(), ChatMode::Ask);
}

#[test]
fn a_mode_change_never_answers_an_open_request() -> Result<(), std::io::Error> {
    let mut app = codex();
    app.handle_agent_event(&AgentEvent::PermissionRequested {
        local_id: 1,
        request: sample_perm("p1", "List files"),
    });
    assert_eq!(shift_tab(&mut app), []);
    assert_eq!(app.apply_deferred_mode(), []);
    assert!(app.prompts.front().is_some());
    assert_eq!(app.settings.mode(), ChatMode::Ask);
    let footer = screen(&mut app, 100, 24)?.pop().unwrap_or_default();
    assert!(footer.contains("Ask → Auto after your answer"), "{footer}");

    app.prompt_shown_at = None;
    let _ = app.handle_key(key(KeyCode::Char('n')));
    assert_eq!(
        app.apply_deferred_mode(),
        [AppAction::ChangeSettings(vec![SettingChange::Approval(
            ApprovalMode::Auto
        )])]
    );
    assert_eq!(app.settings.mode(), ChatMode::Auto);
    Ok(())
}

#[test]
fn full_auto_warns_and_stays_visible() -> Result<(), std::io::Error> {
    let mut app = codex();
    entered(&mut app, "/mode full-auto");
    assert!(last_line(&app).contains("WARNING"));
    let footer = screen(&mut app, 60, 24)?.pop().unwrap_or_default();
    assert!(
        footer.contains("Full Auto (approves everything)"),
        "{footer}"
    );
    let request = AgentEvent::PermissionRequested {
        local_id: 1,
        request: sample_perm("p1", "Remove"),
    };
    assert_eq!(
        app.handle_agent_event(&request),
        [AppAction::RespondPermission {
            request_id: String::from("p1"),
            option_id: String::from("allow_once"),
        }]
    );
    Ok(())
}

#[test]
fn plans_ask_even_when_permissions_are_skipped() {
    let mut app = claude("plan");
    app.skip_permissions = true;
    let mut request = sample_perm("plan", "Approve Plan");
    request.tool_name = None;
    request.command = None;
    if let Some(option) = request.options.first_mut() {
        option.option_id = String::from("exit-plan-default");
    }
    let event = AgentEvent::PermissionRequested {
        local_id: 1,
        request,
    };
    assert_eq!(app.handle_agent_event(&event), []);
    assert!(app.prompts.front().is_some());
}

#[test]
fn a_message_waits_for_the_mode_chosen_at_the_start() {
    let mut app = app(ProviderId::Claude);
    app.settings = ChatSettings::new(ProviderId::Claude, ChatMode::Plan, None);
    assert_eq!(entered(&mut app, "do it"), []);
    let actions = app.handle_agent_event(&connected(&[], vec![claude_mode("default")]));
    assert_eq!(
        actions,
        [
            AppAction::ChangeSettings(vec![
                SettingChange::Approval(ApprovalMode::Ask),
                change("mode", "plan"),
            ]),
            AppAction::SendPrompt(String::from("do it")),
        ]
    );
}

#[test]
fn a_setting_that_failed_does_not_end_the_answer() {
    let mut app = codex();
    entered(&mut app, "question");
    app.handle_agent_event(&AgentEvent::Error {
        local_id: 1,
        message: String::from("Failed to update option 'reasoning_effort': no"),
    });
    assert!(app.is_working());
    app.handle_agent_event(&AgentEvent::Error {
        local_id: 1,
        message: String::from("The connection was lost"),
    });
    assert!(!app.is_working());
}

#[test]
fn a_normal_end_of_a_turn_prints_nothing() {
    for (reason, lines) in [("completed", 0), ("end_turn", 0), ("max_tokens", 1)] {
        let mut app = codex();
        let before = app.items.len();
        app.handle_agent_event(&AgentEvent::TurnCompleted {
            local_id: 1,
            stop_reason: Some(String::from(reason)),
        });
        assert_eq!(app.items.len() - before, lines, "{reason}");
    }
}

#[test]
fn the_screen_names_the_model_and_its_effort() -> Result<(), std::io::Error> {
    let mut app = codex();
    let shown = screen(&mut app, 80, 24)?;
    let count = shown.iter().filter(|row| row.contains("GPT A · medium"));
    assert_eq!(count.count(), 2, "header and status line: {shown:#?}");
    assert!(!shown.concat().contains("· default"));
    entered(&mut app, "/model gpt-b");
    let shown = screen(&mut app, 80, 24)?.concat();
    assert!(shown.contains("GPT B · medium"), "{shown}");
    Ok(())
}

#[test]
fn a_long_list_tells_that_there_is_more() -> Result<(), std::io::Error> {
    let mut app = codex();
    typed(&mut app, "/");
    let count = app.suggest.list.items.len();
    let shown = screen(&mut app, 80, 24)?.concat();
    assert!(shown.contains(&format!("1–8 of {count}")), "{shown}");
    for _ in 0..count {
        let _ = app.handle_key(key(KeyCode::Down));
    }
    let shown = screen(&mut app, 80, 24)?.concat();
    assert!(shown.contains("❯ /quit"), "{shown}");
    Ok(())
}

#[test]
fn files_are_read_when_they_are_needed_and_only_once() {
    let mut app = codex();
    assert_eq!(typed(&mut app, "see me@home "), []);
    assert_eq!(typed(&mut app, "@R"), [AppAction::ReadFiles]);
    app.set_files(Vec::new());
    assert_eq!(typed(&mut app, "EA and @x"), []);
}

#[test]
fn a_changed_earlier_message_is_a_new_one() {
    let mut app = codex();
    entered(&mut app, "hi");
    let _ = app.handle_key(key(KeyCode::Up));
    typed(&mut app, " there");
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.composer.text, "hi there", "typed text stays");

    app.composer.set_text(String::new());
    let _ = app.handle_key(key(KeyCode::Up));
    for _ in 0.."hi".len() {
        let _ = app.handle_key(key(KeyCode::Backspace));
    }
    typed(&mut app, "/");
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.suggest.list.selected, Some(0));
}

#[test]
fn messages_before_the_connection_keep_their_order() {
    let mut app = app(ProviderId::Claude);
    app.settings = ChatSettings::new(ProviderId::Claude, ChatMode::Plan, None);
    assert_eq!(entered(&mut app, "first"), []);
    entered(&mut app, "/mode ask");
    assert!(!app.settings.holds_messages());
    assert_eq!(entered(&mut app, "second"), []);
    let actions = app.handle_agent_event(&connected(&[], vec![claude_mode("default")]));
    let sent: Vec<&str> = actions
        .iter()
        .filter_map(|action| match action {
            AppAction::SendPrompt(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(sent, ["first", "second"]);
}

#[test]
fn a_list_without_room_cannot_be_chosen_from() -> Result<(), std::io::Error> {
    let mut app = codex();
    typed(&mut app, "/");
    screen(&mut app, 60, 10)?;
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.handle_key(key(KeyCode::Enter)), []);
    assert_eq!(app.composer.text, "/");
    typed(&mut app, "m");
    screen(&mut app, 60, 24)?;
    assert!(!app.suggest.list.is_empty());
    Ok(())
}
