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

fn sample_request() -> PermissionRequest {
    PermissionRequest {
        request_id: String::from("req-7"),
        title: String::from("Run tests"),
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
fn cancel_denies_pending_permission_and_cancels_turn() {
    let mut state = CliSessionState {
        turn_active: true,
        pending_permission: Some(sample_request()),
        ..CliSessionState::default()
    };
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "/cancel", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Continue);
    assert!(!state.turn_active);
    assert!(state.pending_permission.is_none());
    assert_eq!(*control.cancels.borrow(), 1);
    assert_eq!(
        *control.permissions.borrow(),
        vec![(String::from("req-7"), String::from("reject_once"))]
    );
    assert!(String::from_utf8_lossy(&out).contains("[cancelled]"));
    assert_eq!(err, [] as [u8; 0]);
}

#[test]
fn unrecognized_permission_input_reprompts_without_approving() {
    let mut state = CliSessionState {
        pending_permission: Some(sample_request()),
        ..CliSessionState::default()
    };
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
    let mut state = CliSessionState {
        turn_active: true,
        ..CliSessionState::default()
    };
    let control = RecordingControl::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let outcome = handle_input_line(&mut state, "/quit", &control, &mut out, &mut err);
    assert_eq!(outcome, InputOutcome::Quit);
    assert_eq!(*control.cancels.borrow(), 1);
}
