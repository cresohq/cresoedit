//! Typing: which key does what, and what a submitted text runs.

use creso_agents::{
    AgentCommand, AgentRunState, ApprovalMode, ConfigOption, ConfigOptionChoice, ModelInfo,
    ProviderId,
};
use creso_chats_client::protocol::ChatAction;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::app::{AppAction, TranscriptItem, TuiApp};
use super::super::picker::PickerKind;
use super::{app, key, screen};
use crate::chat_settings::ChatMode;
use crate::client::testing::{Rig, TestResult, permission};
use crate::switching::PickerOption;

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

fn codex() -> Rig<TuiApp> {
    let mut rig = app(ProviderId::Codex);
    rig.view.choices.providers = ["claude", "codex"]
        .iter()
        .map(|id| PickerOption {
            value: (*id).to_owned(),
            label: (*id).to_owned(),
            detail: String::from("installed"),
        })
        .collect();
    let models = [("gpt-a", "GPT A"), ("gpt-b", "GPT B")];
    let models = models.map(|(id, name)| ModelInfo {
        id: id.to_owned(),
        display_name: name.to_owned(),
        description: None,
        is_default: false,
        efforts: Vec::new(),
        default_effort: None,
    });
    rig.change(|info| {
        info.models = models.into();
        info.config_options = vec![
            option("model", "gpt-a", &["gpt-a", "gpt-b"]),
            option("reasoning_effort", "medium", &["low", "medium", "high"]),
        ]
        .into();
    });
    rig
}

fn claude(mode: &str) -> Rig<TuiApp> {
    let mut rig = app(ProviderId::Claude);
    runs_in(&mut rig, mode);
    rig
}

/// Claude reports that it runs in `mode`.
fn runs_in(rig: &mut Rig<TuiApp>, mode: &str) {
    let mode = option("mode", mode, &["default", "auto", "plan"]);
    rig.change(|info| info.config_options = vec![mode].into());
}

#[test]
fn tab_inserts_the_suggested_next_message() -> TestResult {
    let mut rig = claude("default");
    let suggestion = "Run the tests\nand fix\u{1b}[31m what fails";
    rig.change(|info| info.prompt_suggestion = Some(String::from(suggestion)));
    let rendered = screen(&mut rig.view, 80, 24)?.concat();
    let mark = crate::tui::glyphs::mark();
    assert!(
        rendered.contains(&format!("{mark}Run the tests and fix")),
        "{rendered}"
    );
    assert!(rendered.contains("(Tab)"), "{rendered}");
    let narrow = screen(&mut rig.view, 24, 24)?.concat();
    assert!(
        narrow.contains(&format!("{mark}Run the tests …  (Tab)")),
        "{narrow}"
    );

    // Nothing is sent by itself, and typing hides it until the input is empty again.
    let _ = rig.view.handle_key(key(KeyCode::Enter));
    let _ = typed(&mut rig.view, "x");
    let _ = rig.view.handle_key(key(KeyCode::Tab));
    assert_eq!(rig.view.composer.text, "x");
    let _ = rig.view.handle_key(key(KeyCode::Backspace));
    let _ = rig.view.handle_key(key(KeyCode::Tab));
    assert_eq!(rig.view.composer.text, "Run the tests\nand fix what fails");
    assert_eq!(rig.sent(), Vec::<String>::new());
    let _ = rig.view.handle_key(key(KeyCode::Enter));
    assert_eq!(rig.sent(), ["Run the tests\nand fix what fails"]);
    Ok(())
}

#[test]
fn no_next_message_is_suggested_while_the_agent_works() {
    let mut rig = claude("default");
    rig.change(|info| info.prompt_suggestion = Some(String::from("Go on")));
    rig.works();
    let _ = rig.view.handle_key(key(KeyCode::Tab));
    assert_eq!(rig.view.composer.text, "");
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

fn change(id: &str, value: &str) -> ChatAction {
    ChatAction::SetOption {
        option_id: id.to_owned(),
        value: value.to_owned(),
        only_chat: true,
    }
}

const fn approval(mode: ApprovalMode) -> ChatAction {
    ChatAction::OwnApproval { mode }
}

#[test]
fn settings_are_never_sent_as_a_message() {
    let mut rig = codex();
    for (text, picker) in [
        ("/effort", PickerKind::Effort),
        ("/mode", PickerKind::Mode),
        ("/model", PickerKind::Model),
    ] {
        let opened = entered(&mut rig.view, text);
        assert_eq!(opened, [AppAction::OpenPicker(picker)], "{text}");
    }
    for (text, change) in [
        ("/effort high", change("reasoning_effort", "high")),
        ("/mode auto", approval(ApprovalMode::Auto)),
    ] {
        assert_eq!(entered(&mut rig.view, text), [], "{text}");
        assert_eq!(rig.actions(), [change], "{text}");
    }
    for text in ["/effort extreme", "/mode plan", "/mode wild", "/plan"] {
        assert_eq!(entered(&mut rig.view, text), [], "{text}");
        let told = last_line(&rig.view);
        assert!(told.len() > 10, "{text}: {told}");
        assert_eq!(rig.actions(), [], "{text}");
    }
}

#[test]
fn a_partly_typed_command_runs_nothing() {
    let mut rig = codex();
    for text in ["/c", "/", "/models", "/models gpt-b"] {
        assert_eq!(entered(&mut rig.view, text), [], "{text}");
        assert!(
            last_line(&rig.view).starts_with("Unknown command"),
            "{text}"
        );
        assert_eq!(rig.view.composer.text, text, "the text can be corrected");
    }
    assert_eq!(rig.actions(), []);
    for text in ["/tmp/file is broken", " /models"] {
        entered(&mut rig.view, text);
        assert_eq!(rig.sent(), [text]);
    }
}

#[test]
fn enter_runs_the_highlighted_entry() {
    let mut rig = codex();
    let app = &mut rig.view;
    typed(app, "/");
    let _ = app.handle_key(key(KeyCode::Down));
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(
        app.handle_key(key(KeyCode::Enter)),
        [AppAction::OpenPicker(PickerKind::Effort)]
    );
    assert_eq!(app.composer.text, "");

    // A complete command runs as typed, although the list starts with another one.
    assert_eq!(
        entered(app, "/mode"),
        [AppAction::OpenPicker(PickerKind::Mode)]
    );

    typed(app, "/effort lo");
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.handle_key(key(KeyCode::Enter)), []);
    assert_eq!(rig.actions(), [change("reasoning_effort", "low")]);
}

#[test]
fn the_agents_commands_go_to_the_agent() {
    let mut rig = codex();
    let command = AgentCommand {
        name: String::from("review"),
        description: String::from("Review the diff"),
        input_hint: None,
    };
    rig.change(|info| info.commands = Some([command].into()));
    entered(&mut rig.view, "/review all");
    assert_eq!(rig.sent(), ["/review all"]);
    rig.change(|info| info.commands = Some([].into()));
    entered(&mut rig.view, "/review");
    assert_eq!(rig.sent(), [] as [&str; 0]);
}

#[test]
fn shift_tab_goes_to_the_next_mode() {
    let mut rig = claude("default");
    shift_tab(&mut rig.view);
    assert_eq!(rig.view.client.settings.mode(), ChatMode::Auto);
    shift_tab(&mut rig.view);
    let pending = rig.view.client.settings.pending_mode();
    assert_eq!(pending, Some(ChatMode::Plan));
    runs_in(&mut rig, "plan");
    assert_eq!(rig.view.client.settings.mode(), ChatMode::Plan);
    shift_tab(&mut rig.view);
    runs_in(&mut rig, "default");
    assert_eq!(rig.view.client.settings.mode(), ChatMode::Ask);
}

#[test]
fn a_mode_change_never_answers_an_open_request() -> Result<(), std::io::Error> {
    let mut rig = codex();
    rig.asks(vec![permission("p1", "List files")]);
    assert_eq!(shift_tab(&mut rig.view), []);
    assert_eq!(rig.actions(), []);
    let footer = screen(&mut rig.view, 100, 24)?.pop().unwrap_or_default();
    assert!(footer.contains("Ask → Auto after your answer"), "{footer}");

    rig.view.prompt_shown_at = None;
    let _ = rig.view.handle_key(key(KeyCode::Char('n')));
    let denied = crate::client::testing::allowed("p1", "reject_once");
    assert_eq!(rig.actions(), [denied, approval(ApprovalMode::Auto)]);
    Ok(())
}

#[test]
fn full_auto_warns_and_stays_visible() -> Result<(), std::io::Error> {
    let mut rig = codex();
    entered(&mut rig.view, "/mode full-auto");
    assert!(last_line(&rig.view).contains("WARNING"));
    let footer = screen(&mut rig.view, 60, 24)?.pop().unwrap_or_default();
    assert!(
        footer.contains("Full Auto (approves everything)"),
        "{footer}"
    );
    Ok(())
}

#[test]
fn a_list_that_is_not_there_yet_wakes_the_agent() {
    let mut rig = codex();
    rig.change(|info| {
        info.hub_connected = false;
        info.run_state = AgentRunState::Idle;
        info.config_options = Vec::new().into();
    });
    rig.view.open_picker(PickerKind::Effort);
    assert!(rig.view.picker.is_none());
    assert!(last_line(&rig.view).contains("still connecting"));
    assert_eq!(rig.actions(), [ChatAction::Connect]);
}

#[test]
fn the_queue_is_shown_sent_and_dropped() {
    let mut rig = codex();
    entered(&mut rig.view, "/queue");
    assert_eq!(last_line(&rig.view), "No message waits.");
    rig.change(|info| {
        info.prompt_queue.enqueue(String::from("later"), Vec::new());
        info.queue_paused = true;
    });
    entered(&mut rig.view, "/queue");
    assert!(last_line(&rig.view).contains("later"));
    assert_eq!(rig.actions(), []);
    entered(&mut rig.view, "/queue send");
    assert_eq!(rig.actions(), [ChatAction::ResumeQueue]);
    entered(&mut rig.view, "/queue clear");
    assert_eq!(rig.actions(), [ChatAction::ClearQueue { keep: None }]);
}

#[test]
fn tab_completes_without_running() {
    let mut rig = codex();
    let app = &mut rig.view;
    typed(app, "/mod");
    assert_eq!(app.handle_key(key(KeyCode::Tab)), []);
    assert_eq!(app.composer.text, "/mode ");
    typed(app, "f");
    assert_eq!(app.handle_key(key(KeyCode::Tab)), []);
    assert_eq!(app.composer.text, "/mode full-auto");
    assert_eq!(app.client.settings.mode(), ChatMode::Ask);
}

#[test]
fn escape_closes_the_list_until_the_text_changes() {
    let mut rig = codex();
    let app = &mut rig.view;
    typed(app, "/mo");
    let _ = app.handle_key(key(KeyCode::Esc));
    assert!(app.suggest.list.is_empty());
    typed(app, "d");
    assert!(!app.suggest.list.is_empty());
}

#[test]
fn up_and_down_move_the_cursor_before_the_history() {
    let mut rig = codex();
    let app = &mut rig.view;
    entered(app, "earlier");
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
    let mut rig = codex();
    let app = &mut rig.view;
    entered(app, "question");
    entered(app, "/mode ask");
    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer.text, "/mode ask");
    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer.text, "question");
    let _ = app.handle_key(key(KeyCode::Down));
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.composer.text, "");
}

#[test]
fn the_screen_names_the_model_and_its_effort() -> Result<(), std::io::Error> {
    let mut rig = codex();
    let app = &mut rig.view;
    let shown = screen(app, 80, 24)?;
    let count = shown.iter().filter(|row| row.contains("GPT A · medium"));
    assert_eq!(count.count(), 2, "header and status line: {shown:#?}");
    assert!(!shown.concat().contains("· default"));
    entered(app, "/model gpt-b");
    let shown = screen(app, 80, 24)?.concat();
    assert!(shown.contains("GPT B · medium"), "{shown}");
    Ok(())
}

#[test]
fn a_long_list_tells_that_there_is_more() -> Result<(), std::io::Error> {
    let mut rig = codex();
    let app = &mut rig.view;
    typed(app, "/");
    let count = app.suggest.list.items.len();
    let shown = screen(app, 80, 24)?.concat();
    assert!(shown.contains(&format!("1–8 of {count}")), "{shown}");
    for _ in 0..count {
        let _ = app.handle_key(key(KeyCode::Down));
    }
    let shown = screen(app, 80, 24)?.concat();
    assert!(
        shown.contains(&format!("{}/quit", crate::tui::glyphs::mark())),
        "{shown}"
    );
    Ok(())
}

#[test]
fn files_are_read_when_they_are_needed_and_only_once() {
    let mut rig = codex();
    let app = &mut rig.view;
    assert_eq!(typed(app, "see me@home "), []);
    assert_eq!(typed(app, "@R"), [AppAction::ReadFiles]);
    app.set_files(Vec::new());
    assert_eq!(typed(app, "EA and @x"), []);
}

#[test]
fn a_changed_earlier_message_is_a_new_one() {
    let mut rig = codex();
    let app = &mut rig.view;
    entered(app, "hi");
    let _ = app.handle_key(key(KeyCode::Up));
    typed(app, " there");
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.composer.text, "hi there", "typed text stays");

    app.composer.set_text(String::new());
    let _ = app.handle_key(key(KeyCode::Up));
    for _ in 0.."hi".len() {
        let _ = app.handle_key(key(KeyCode::Backspace));
    }
    typed(app, "/");
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.suggest.list.selected, Some(0));
}

#[test]
fn a_list_without_room_cannot_be_chosen_from() -> Result<(), std::io::Error> {
    let mut rig = codex();
    let app = &mut rig.view;
    typed(app, "/");
    screen(app, 60, 10)?;
    let _ = app.handle_key(key(KeyCode::Down));
    assert_eq!(app.handle_key(key(KeyCode::Enter)), []);
    assert_eq!(app.composer.text, "/");
    typed(app, "m");
    screen(app, 60, 24)?;
    assert!(!app.suggest.list.is_empty());
    Ok(())
}
