use std::time::{Duration, Instant};

use creso_agents::{PlanPhase, PlanTodo, PlanTodoStatus, ProviderId, ToolCallInfo, ToolCallStatus};
use creso_chats_client::connection::LineEnd;
use creso_chats_client::protocol::ChatAction;
use creso_chats_client::words::ChatError;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::app::{AppAction, TranscriptItem, TuiApp};
use super::picker::{PickerKind, PickerState};
use super::render::render;
use crate::client::testing::{
    Rig, Shows, TestResult, allowed, assistant, decided, permission, plan, user,
};
use crate::client::{ChatEntry, Client};
use crate::switching::{PickerOption, chat_entries};

mod input;

impl Shows for TuiApp {
    fn client(&mut self) -> &mut Client {
        &mut self.client
    }

    fn heard(&mut self) {
        self.follow_chat();
    }
}

fn app(provider: ProviderId) -> Rig<TuiApp> {
    let mut rig = Rig::ready(provider).shown_by(TuiApp::new);
    rig.view.follow_chat();
    rig
}

fn test_app() -> Rig<TuiApp> {
    app(ProviderId::Antigravity)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn screen(app: &mut TuiApp, width: u16, height: u16) -> Result<Vec<String>, std::io::Error> {
    let io_error = |err| std::io::Error::other(format!("{err:?}"));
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
    let rows = symbols.chunks(usize::from(width));
    Ok(rows.map(<[&str]>::concat).collect())
}

/// What the chat itself said, without the notices of the program.
fn said(app: &TuiApp) -> Vec<TranscriptItem> {
    let items = app.items.iter();
    let said = items.filter(|item| !matches!(item, TranscriptItem::Notice(_)));
    said.cloned().collect()
}

#[test]
fn streams_assistant_text_and_updates_tool_in_place() {
    let mut rig = test_app();
    let mut answer = assistant(1, "");
    answer.is_streaming = true;
    answer.tool_calls.push(ToolCallInfo {
        call_id: String::from("t1"),
        summary: String::from("Reading Cargo.toml"),
        status: ToolCallStatus::Running,
        ..ToolCallInfo::default()
    });
    rig.says(vec![answer.clone()]);
    for text in ["Hello ", "Hello world"] {
        answer.text = text.to_owned();
        for call in &mut answer.tool_calls {
            call.status = ToolCallStatus::Completed;
        }
        rig.says(vec![answer.clone()]);
    }
    assert_eq!(
        said(&rig.view),
        [
            TranscriptItem::Tool {
                call_id: String::from("t1"),
                label: String::from("Reading Cargo.toml"),
                status: ToolCallStatus::Completed,
            },
            TranscriptItem::Assistant(String::from("Hello world")),
        ]
    );
}

#[test]
fn composer_sends_multiline_prompt_and_supports_history() {
    let mut rig = test_app();
    let app = &mut rig.view;
    for ch in "hi".chars() {
        let _ = app.handle_key(key(KeyCode::Char(ch)));
    }
    let _ = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
    let _ = app.handle_key(key(KeyCode::Char('!')));
    let _ = app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.composer.text, "");
    let _ = app.handle_key(key(KeyCode::Up));
    assert_eq!(app.composer.text, "hi\n!");
    assert_eq!(rig.sent(), ["hi\n!"]);
}

#[test]
fn permission_overlay_queues_and_renders_queued_badge() -> TestResult {
    let mut rig = test_app();
    rig.asks(vec![
        permission("p1", "First cmd"),
        permission("p2", "Second cmd"),
    ]);
    let rendered = screen(&mut rig.view, 80, 24)?.concat();
    assert!(rendered.contains("First cmd"));
    assert!(rendered.contains("+1 queued"));
    assert!(!rendered.contains("Second cmd"));

    // Default selection is Deny, and keys are ignored during the grace window.
    assert_eq!(rig.view.prompt_cursor, 2);
    let _ = rig.view.handle_key(key(KeyCode::Enter));

    // After the grace window, Ctrl+Y is ignored and pressing '1' approves.
    rig.view.prompt_shown_at = None;
    let ctrl_y = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL);
    let _ = rig.view.handle_key(ctrl_y);
    assert_eq!(rig.actions(), []);
    let _ = rig.view.handle_key(key(KeyCode::Char('1')));
    assert_eq!(rig.actions(), [allowed("p1", "allow_once")]);
    assert!(rig.view.prompt_guard_active(), "the next one is new");
    assert_eq!(rig.view.client.prompts.waiting(), 0);
    Ok(())
}

#[test]
fn permission_overlay_preselects_deny_and_ignores_ctrl_combos_in_composer() {
    let mut rig = test_app();
    let app = &mut rig.view;
    app.composer.set_text(String::from("hello world"));
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
    assert_eq!(app.composer.text, "hello ");
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert_eq!(app.composer.cursor, 0);
    let _ = app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert_eq!(app.composer.text, "hello ");
}

#[test]
fn transcript_scrolls_to_end_after_wrapping_long_lines() -> TestResult {
    let mut rig = test_app();
    let answer = format!("{}TAIL_MARKER_END", "word ".repeat(80));
    rig.says(vec![assistant(1, &answer)]);
    let rendered = screen(&mut rig.view, 40, 12)?.concat();
    assert!(rendered.contains("TAIL_MARKER_END"));
    Ok(())
}

#[test]
fn composer_grows_and_shows_tail_of_wrapped_input() -> TestResult {
    let mut rig = test_app();
    let app = &mut rig.view;
    let long = format!("{} COMPOSER_END", "a".repeat(120));
    app.composer.set_text(long);

    let rendered = screen(&mut rig.view, 40, 16)?.concat();
    assert!(rendered.contains("COMPOSER_END"), "rendered: {rendered}");
    Ok(())
}

#[test]
fn plan_overlay_shows_scroll_indicator_and_phases() -> TestResult {
    let mut rig = test_app();
    let steps = (1..=20).map(|step| format!("Step {step}: do work"));
    let mut long = plan("plan-scroll", "Big Plan");
    long.plan_markdown = steps.collect::<Vec<_>>().join("\n");
    long.phases = vec![PlanPhase {
        name: String::from("Verification"),
        todos: vec![PlanTodo {
            id: String::from("t1"),
            content: String::from("Run tests"),
            status: PlanTodoStatus::Pending,
        }],
    }];
    rig.change(|info| info.pending_plan = Some(long));
    let rendered = screen(&mut rig.view, 70, 16)?.concat();
    assert!(rendered.contains("Big Plan"));
    assert!(rendered.contains("more (PgUp/PgDn)"));
    Ok(())
}

#[test]
fn a_plan_is_accepted_with_y() {
    let mut rig = test_app();
    rig.change(|info| info.pending_plan = Some(plan("plan-1", "Refactor")));
    rig.view.prompt_shown_at = None;
    let _ = rig.view.handle_key(key(KeyCode::Char('y')));
    assert_eq!(rig.actions(), [decided("plan-1", true)]);
}

#[test]
fn rapid_typing_keeps_resetting_prompt_guard() {
    let mut rig = test_app();
    rig.asks(vec![permission("p1", "cmd")]);
    rig.view.prompt_shown_at = Instant::now().checked_sub(Duration::from_millis(250));
    assert!(rig.view.prompt_guard_active());
    for ch in "why".chars() {
        let _ = rig.view.handle_key(key(KeyCode::Char(ch)));
        assert!(rig.view.prompt_guard_active());
    }
    assert_eq!(rig.actions(), []);
}

#[test]
fn typing_that_starts_after_the_guard_does_not_answer() {
    let after_guard = || Instant::now().checked_sub(Duration::from_millis(500));
    let mut rig = test_app();
    rig.asks(vec![permission("p1", "cmd")]);
    rig.view.prompt_shown_at = after_guard();
    for ch in "why 1".chars() {
        let _ = rig.view.handle_key(key(KeyCode::Char(ch)));
    }
    assert_eq!(rig.actions(), []);

    // After a pause, `y` is an answer again.
    rig.view.prompt_shown_at = after_guard();
    let _ = rig.view.handle_key(key(KeyCode::Char('y')));
    assert_eq!(rig.actions(), [allowed("p1", "allow_once")]);
}

#[test]
fn a_request_answered_elsewhere_leaves_the_screen_and_the_draft_stays() -> TestResult {
    let mut rig = test_app();
    rig.view.composer.set_text(String::from("half a mess"));
    rig.asks(vec![permission("p1", "First cmd")]);
    assert!(
        screen(&mut rig.view, 80, 24)?
            .concat()
            .contains("First cmd")
    );
    rig.asks(Vec::new());
    let rendered = screen(&mut rig.view, 80, 24)?.concat();
    assert!(!rendered.contains("First cmd"), "{rendered}");
    assert!(rendered.contains("half a mess"), "{rendered}");
    Ok(())
}

#[test]
fn a_manager_that_starts_again_moves_nothing() -> TestResult {
    let mut rig = test_app();
    let lines: Vec<_> = (0..60).map(|line| format!("line {line}\n")).collect();
    let transcript = || vec![user(1, "Go"), assistant(2, &lines.concat())];
    rig.says(transcript());
    rig.view.composer.set_text(String::from("draft"));
    rig.view.picker = Some(PickerState::new(
        PickerKind::Mode,
        vec![PickerOption {
            value: String::from("ask"),
            label: String::from("Ask"),
            detail: String::from("current"),
        }],
    ));
    let _ = rig.view.handle_key(key(KeyCode::PageUp));
    let items = rig.view.items.clone();
    // The status line changes while there is no connection.
    let transcript_rows = |app: &mut TuiApp| -> Result<Vec<String>, std::io::Error> {
        let rows = screen(app, 80, 24)?.into_iter();
        Ok(rows.take(15).collect())
    };
    let before = transcript_rows(&mut rig.view)?;
    rig.ends(LineEnd::Lost);
    assert_eq!(transcript_rows(&mut rig.view)?, before);
    let status = screen(&mut rig.view, 80, 24)?.concat();
    assert!(status.contains("reconnecting…"), "{status}");
    rig.connect();
    rig.loads(true);
    rig.says(transcript());
    assert_eq!(transcript_rows(&mut rig.view)?, before);
    assert_eq!(rig.view.items, items);
    assert_eq!(rig.view.composer.text, "draft");
    assert!(rig.view.picker.is_some());

    // Even when a crash drops unsaved streaming lines at the bottom, the viewport stays put.
    let shorter = lines.iter().take(50).cloned().collect::<String>();
    rig.ends(LineEnd::Lost);
    rig.connect();
    rig.loads(true);
    rig.says(vec![user(1, "Go"), assistant(2, &shorter)]);
    assert_eq!(transcript_rows(&mut rig.view)?, before);
    assert_eq!(rig.view.composer.text, "draft");
    assert!(rig.view.picker.is_some());
    Ok(())
}

#[test]
fn who_reads_further_up_stays_there_while_the_answer_grows() -> TestResult {
    let mut rig = test_app();
    let lines = |count: usize| -> String {
        let lines = (0..count).map(|line| format!("line {line}\n\n"));
        lines.collect()
    };
    rig.says(vec![assistant(1, &lines(40))]);
    screen(&mut rig.view, 60, 20)?;
    let _ = rig.view.handle_key(key(KeyCode::PageUp));
    let before = screen(&mut rig.view, 60, 20)?;
    rig.says(vec![assistant(1, &lines(60))]);
    assert_eq!(screen(&mut rig.view, 60, 20)?, before);
    Ok(())
}

#[test]
fn waiting_messages_are_shown_above_the_input() -> TestResult {
    let mut rig = test_app();
    rig.works();
    rig.change(|info| {
        for text in ["one", "two", "three", "four", "five"] {
            info.prompt_queue.enqueue(text.to_owned(), Vec::new());
        }
    });
    let rendered = screen(&mut rig.view, 80, 24)?.concat();
    for (part, is_shown) in [("⧗ three", true), ("⧗ four", false), ("and 2 more", true)] {
        assert_eq!(rendered.contains(part), is_shown, "{part}: {rendered}");
    }
    Ok(())
}

#[test]
fn a_waiting_message_uses_the_whole_row() -> TestResult {
    let text = format!("{} end", "日本 word ".repeat(9));
    for (width, is_whole) in [(120, true), (70, false)] {
        let mut rig = test_app();
        rig.works();
        rig.change(|info| {
            info.prompt_queue.enqueue(text.clone(), Vec::new());
        });
        let rows = screen(&mut rig.view, width, 24)?;
        let row = rows.iter().find(|row| row.contains('⧗')).ok_or("no row")?;
        assert_eq!(row.contains("end"), is_whole, "{width}: {row}");
        assert_eq!(row.contains('…'), !is_whole, "{width}: {row}");
    }
    Ok(())
}

#[test]
fn picker_preselects_current_entry() {
    let picker = PickerState::new(
        PickerKind::Provider,
        vec![
            PickerOption {
                value: String::from("claude"),
                label: String::from("Claude"),
                detail: String::from("installed"),
            },
            PickerOption {
                value: String::from("codex"),
                label: String::from("Codex"),
                detail: String::from("current · installed"),
            },
        ],
    );
    assert_eq!(picker.selected, 1);
}

#[test]
fn typing_searches_the_saved_chats() {
    let mut rig = test_app();
    let entry = |id: &str, title: &str, provider| ChatEntry {
        id: id.to_owned(),
        title: title.to_owned(),
        provider,
        age: None,
        is_working: false,
        is_current: false,
    };
    let chats = [
        entry("a", "Fix the parser", ProviderId::Claude),
        entry("b", "Fix the docs", ProviderId::Codex),
        entry("c", "Parser tests", ProviderId::Codex),
    ];
    let found = |app: &TuiApp| -> Vec<String> {
        let picker = app.picker.iter();
        let items = picker.flat_map(|picker| &picker.items);
        items.map(|item| item.value.clone()).collect()
    };
    for kind in [PickerKind::Chats, PickerKind::Archived] {
        rig.view.picker = Some(PickerState::new(kind, chat_entries(&chats)));
        for ch in "PARSER codex".chars() {
            let _ = rig.view.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(found(&rig.view), ["c"], "{kind:?}");
        for _ in 0.." codex".len() {
            let _ = rig.view.handle_key(key(KeyCode::Backspace));
        }
        assert_eq!(found(&rig.view), ["a", "c"], "{kind:?}");
    }
}

#[test]
fn usage_limit_error_prompts_explicit_switch_without_auto_switching() {
    let mut rig = test_app();
    let limit = String::from("Usage limit reached. Try again later.");
    rig.change(|info| info.last_error = Some(ChatError::Message(limit)));
    assert!(rig.view.usage_limit_notice.is_some());
    assert_eq!(rig.actions(), []);
    assert_eq!(
        rig.view.handle_key(key(KeyCode::Char('p'))),
        [AppAction::OpenPicker(PickerKind::Provider)]
    );
    assert!(rig.view.usage_limit_notice.is_none());
}

#[test]
fn only_an_answer_that_reports_a_limit_opens_the_overlay() {
    for (answer, is_limit) in [
        (
            "Error handling retries HTTP 429 rate_limit responses.",
            false,
        ),
        ("You've hit your limit · resets 5pm (Europe/Berlin)", true),
    ] {
        let mut rig = test_app();
        rig.works();
        rig.says(vec![user(1, "Go"), assistant(2, answer)]);
        rig.rests();
        assert_eq!(rig.view.usage_limit_notice.is_some(), is_limit, "{answer}");
    }
}

#[test]
fn a_chat_that_never_started_ends_the_program() {
    let mut rig = Rig::ready(ProviderId::Claude).shown_by(TuiApp::new);
    rig.ends(LineEnd::NotUnderstood);
    assert!(rig.view.failure.is_none(), "the transcript stays readable");
    let version = String::from("9.0.0");
    let settings = crate::chat_settings::ChatSettings::new(ProviderId::Claude, None, None, None);
    let mut rig = Rig::new(crate::client::Goal::New, settings).shown_by(TuiApp::new);
    rig.ends(LineEnd::UpdateThisProgram(version));
    assert!(rig.view.failure.is_some());
}

#[test]
fn delegation_belongs_to_the_chat() {
    let mut rig = test_app();
    for (command, enabled) in [("/delegate on", true), ("/delegate off", false)] {
        rig.view.composer.set_text(String::from(command));
        let _ = rig.view.handle_key(key(KeyCode::Enter));
        assert_eq!(rig.actions(), [ChatAction::Delegate { enabled }]);
    }
}
