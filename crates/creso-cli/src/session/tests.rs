use std::cell::RefCell;

use creso_agents::{PermissionOption, PermissionOptionKind, PermissionRequest};

use super::{InputOutcome, SessionControl, handle_input_line};
use crate::events::CliSessionState;

#[derive(Default)]
struct RecordingControl {
    prompts: RefCell<Vec<String>>,
    cancels: RefCell<usize>,
    permissions: RefCell<Vec<(String, String)>>,
    plans: RefCell<Vec<(String, bool)>>,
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

#[test]
fn answering_front_permission_promotes_next_queued_prompt() {
    let mut state = CliSessionState::default();
    state.enqueue_permission(sample_request("req-1", "First command"));
    state.enqueue_permission(sample_request("req-2", "Second command"));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "1", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Continue);
    assert_eq!(
        *control.permissions.borrow(),
        vec![(String::from("req-1"), String::from("allow_once"))]
    );
    assert_eq!(
        state
            .pending_permission
            .as_ref()
            .map(|r| r.request_id.as_str()),
        Some("req-2")
    );
    assert!(String::from_utf8_lossy(&out).contains("Second command"));
    assert_eq!(err, [] as [u8; 0]);
}

#[test]
fn cancel_denies_all_queued_permissions_and_cancels_turn() {
    let mut state = CliSessionState::default();
    state.turn_active = true;
    state.pending_plan_id = Some(String::from("plan-1"));
    state.enqueue_permission(sample_request("req-7", "First"));
    state.enqueue_permission(sample_request("req-8", "Second"));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "/cancel", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Continue);
    assert!(!state.turn_active);
    assert!(state.pending_permission.is_none());
    assert_eq!(state.queued_permission_count(), 0);
    assert!(state.pending_plan_id.is_none());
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
    state.enqueue_permission(sample_request("req-7", "Run tests"));
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "huh?", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Continue);
    assert!(state.pending_permission.is_some());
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
