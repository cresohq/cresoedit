use std::cell::RefCell;

use creso_agents::{
    AgentPlan, ApprovalMode, PLAN_CONTINUE_PROMPT, PermissionOption, PermissionOptionKind,
    PermissionRequest, PlanDecision, ProviderId,
};

use super::{
    InputOutcome, SessionControl, continue_accepted_plan, handle_input_line, send_settings,
};
use crate::chat_settings::{ChatMode, ChatSettings, SettingChange};
use crate::events::CliSessionState;
use crate::prompts::PendingPrompt;

#[derive(Default)]
struct RecordingControl {
    prompts: RefCell<Vec<String>>,
    cancels: RefCell<usize>,
    permissions: RefCell<Vec<(String, String)>>,
    plans: RefCell<Vec<(String, bool)>>,
    mode_switches: RefCell<usize>,
    settings: RefCell<Vec<SettingChange>>,
}

impl SessionControl for RecordingControl {
    fn send_prompt(&self, prompt: String) -> Result<(), String> {
        self.prompts.borrow_mut().push(prompt);
        Ok(())
    }

    fn cancel_turn(&self) -> Result<(), String> {
        *self.cancels.borrow_mut() += 1;
        Ok(())
    }

    fn respond_permission(&self, request_id: String, option_id: String) -> Result<(), String> {
        self.permissions.borrow_mut().push((request_id, option_id));
        Ok(())
    }

    fn respond_plan(&self, request_id: String, accepted: bool) -> Result<(), String> {
        self.plans.borrow_mut().push((request_id, accepted));
        Ok(())
    }

    fn leave_plan_mode(&self) -> Result<(), String> {
        *self.mode_switches.borrow_mut() += 1;
        Ok(())
    }

    fn change_setting(&self, change: SettingChange) -> Result<(), String> {
        self.settings.borrow_mut().push(change);
        Ok(())
    }
}

fn sample_request(id: &str, title: &str) -> PermissionRequest {
    PermissionRequest {
        request_id: String::from(id),
        title: String::from(title),
        detail: String::new(),
        tool_name: Some(String::from("run_command")),
        command: Some(String::from("cargo test")),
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

fn sample_plan(id: &str) -> PendingPrompt {
    PendingPrompt::Plan(AgentPlan {
        request_id: String::from(id),
        tool_call_id: String::new(),
        name: Some(String::from(id)),
        overview: None,
        plan_markdown: String::new(),
        todos: Vec::new(),
        phases: Vec::new(),
        decision: PlanDecision::Pending,
    })
}

#[test]
fn answers_go_to_the_prompt_on_screen_when_plans_and_permissions_mix() {
    let mut state = CliSessionState::default();
    state.prompts.enqueue(sample_plan("plan-1"));
    state
        .prompts
        .enqueue(PendingPrompt::Permission(sample_request("req-1", "Delete")));
    state.prompts.enqueue(sample_plan("plan-2"));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    handle_input_line(&mut state, "y", &control, &mut out, &mut err);
    assert!(control.permissions.borrow().is_empty());
    assert!(String::from_utf8_lossy(&out).ends_with("(default: deny): "));

    handle_input_line(&mut state, "n", &control, &mut out, &mut err);
    assert!(String::from_utf8_lossy(&out).ends_with("Accept plan? [y/N]: "));

    handle_input_line(&mut state, "", &control, &mut out, &mut err);
    assert_eq!(
        *control.permissions.borrow(),
        vec![(String::from("req-1"), String::from("reject_once"))]
    );
    assert_eq!(
        *control.plans.borrow(),
        vec![
            (String::from("plan-1"), true),
            (String::from("plan-2"), false)
        ]
    );
    assert!(state.prompts.front().is_none());
}

#[test]
fn answering_front_permission_promotes_next_queued_prompt() {
    let mut state = CliSessionState::default();
    state
        .prompts
        .enqueue(PendingPrompt::Permission(sample_request(
            "req-1",
            "First command",
        )));
    state
        .prompts
        .enqueue(PendingPrompt::Permission(sample_request(
            "req-2",
            "Second command",
        )));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "1", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Continue);
    assert_eq!(
        *control.permissions.borrow(),
        vec![(String::from("req-1"), String::from("allow_once"))]
    );
    assert!(matches!(
        state.prompts.front(),
        Some(PendingPrompt::Permission(request)) if request.request_id == "req-2"
    ));
    assert!(String::from_utf8_lossy(&out).contains("Second command"));
    assert_eq!(err, [] as [u8; 0]);
}

#[test]
fn cancel_denies_all_queued_permissions_and_cancels_turn() {
    let mut state = CliSessionState::default();
    state.turn_active = true;
    state.prompts.enqueue(sample_plan("plan-1"));
    state
        .prompts
        .enqueue(PendingPrompt::Permission(sample_request("req-7", "First")));
    state
        .prompts
        .enqueue(PendingPrompt::Permission(sample_request("req-8", "Second")));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "/cancel", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Continue);
    assert!(!state.turn_active);
    assert!(state.prompts.front().is_none());
    assert_eq!(*control.cancels.borrow(), 1);
    assert_eq!(
        *control.permissions.borrow(),
        vec![
            (String::from("req-7"), String::from("reject_once")),
            (String::from("req-8"), String::from("reject_once")),
        ]
    );
    assert_eq!(
        *control.plans.borrow(),
        vec![(String::from("plan-1"), false)]
    );
    assert!(String::from_utf8_lossy(&out).contains("[cancelled]"));
    assert_eq!(err, [] as [u8; 0]);
}

#[test]
fn unrecognized_permission_input_reprompts_without_approving() {
    let mut state = CliSessionState::default();
    state
        .prompts
        .enqueue(PendingPrompt::Permission(sample_request(
            "req-7",
            "Run tests",
        )));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "huh?", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Continue);
    assert!(state.prompts.front().is_some());
    assert!(control.permissions.borrow().is_empty());
    assert!(String::from_utf8_lossy(&out).contains("Unrecognized choice"));
}

#[test]
fn quit_cancels_active_turn_and_signals_exit() {
    let mut state = CliSessionState::default();
    state.turn_active = true;
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "/quit", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Quit);
    assert_eq!(*control.cancels.borrow(), 1);
}

#[test]
fn accepted_plan_starts_once_after_the_planning_turn() {
    let mut state = CliSessionState::default();
    state.has_agent_mode = true;
    state.turn_active = true;
    state.prompts.enqueue(sample_plan("plan-1"));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    handle_input_line(&mut state, "y", &control, &mut out, &mut err);
    continue_accepted_plan(&mut state, &control, &mut err);
    assert!(control.prompts.borrow().is_empty());
    assert_eq!(*control.mode_switches.borrow(), 1);

    state.turn_active = false;
    continue_accepted_plan(&mut state, &control, &mut err);
    continue_accepted_plan(&mut state, &control, &mut err);
    assert_eq!(*control.prompts.borrow(), vec![PLAN_CONTINUE_PROMPT]);
    assert!(state.turn_active);
}

/// What the chat gets from reading `stdin` to its end.
fn read_stdin(
    stdin: impl std::io::BufRead + Send + 'static,
) -> Result<Vec<String>, std::io::Error> {
    let (tx, rx) = std::sync::mpsc::channel();
    super::spawn_stdin_reader(stdin, tx)?;
    Ok(rx
        .iter()
        .map(|message| match message {
            super::LoopMessage::Input(line) => line.trim().to_owned(),
            super::LoopMessage::Unreadable(reason) => format!("unreadable: {reason}"),
            super::LoopMessage::Eof => String::from("end"),
            super::LoopMessage::Agent(_) | super::LoopMessage::Signal => String::from("other"),
        })
        .collect())
}

#[test]
fn a_line_that_is_not_utf8_is_reported_and_reading_goes_on() -> Result<(), std::io::Error> {
    let seen = read_stdin(std::io::Cursor::new(b"one\n\xff\xfe\ntwo\n".to_vec()))?;
    let unreadable = "unreadable: the line is not UTF-8 text and was not sent";
    assert_eq!(seen, ["one", unreadable, "two", "end"]);
    Ok(())
}

#[test]
fn input_that_breaks_off_is_reported_and_ends_the_chat() -> Result<(), std::io::Error> {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("terminal is gone"))
        }
    }
    let seen = read_stdin(std::io::BufReader::new(std::io::Read::chain(
        std::io::Cursor::new("one\n"),
        Broken,
    )))?;
    assert_eq!(seen, ["one", "unreadable: terminal is gone", "end"]);
    Ok(())
}

#[test]
fn mode_and_effort_change_the_session_and_answer_nothing() {
    let mut state = CliSessionState::default();
    state
        .prompts
        .enqueue(PendingPrompt::Permission(sample_request("req-1", "Delete")));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();
    handle_input_line(&mut state, "/effort", &control, &mut out, &mut err);
    let early = String::from_utf8_lossy(&std::mem::take(&mut out)).into_owned();
    assert!(early.contains("still connecting"), "{early}");
    state.settings.connect(&[], &[]);

    for line in ["/mode full-auto", "/mode", "/mode plan", "/effort high"] {
        handle_input_line(&mut state, line, &control, &mut out, &mut err);
    }
    assert_eq!(
        *control.settings.borrow(),
        [SettingChange::Approval(ApprovalMode::AutoApprove)]
    );
    assert!(control.permissions.borrow().is_empty());
    assert!(control.prompts.borrow().is_empty());
    assert!(state.prompts.front().is_some());
    let out = String::from_utf8_lossy(&out);
    for part in [
        "WARNING: Full Auto",
        "full-auto (available: ask, auto, full-auto)",
        "Codex has no plan mode",
        "Codex has no effort levels",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
}

#[test]
fn a_message_waits_until_the_chosen_effort_applies() {
    let mut state = CliSessionState::default();
    state.settings =
        ChatSettings::new(ProviderId::Codex, ChatMode::Ask, Some(String::from("high")));
    let control = RecordingControl::default();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    handle_input_line(&mut state, "hello", &control, &mut out, &mut err);
    send_settings(&mut state, &control, &mut err);
    assert!(control.prompts.borrow().is_empty());

    state.settings.connect(&[], &[]);
    send_settings(&mut state, &control, &mut err);
    assert_eq!(*control.prompts.borrow(), ["hello"]);
}
