//! Interactive chat loop connecting `AgentHub` events and stdin commands.

use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::thread;

use creso_agents::{AgentEvent, AgentHub, LocalSessionId, SessionLaunchSpec};

use crate::events::{CliSessionState, handle_event};
use crate::permissions::{deny_option_id, parse_permission_choice, reply_option_id};

enum LoopMessage {
    Agent(Box<AgentEvent>),
    Input(String),
    Eof,
}

/// Abstract session control operations so input/cancellation logic can be unit tested.
trait SessionControl {
    fn send_prompt(&self, prompt: String) -> Result<(), String>;
    fn cancel_turn(&self) -> Result<(), String>;
    fn respond_permission(&self, request_id: String, option_id: String) -> Result<(), String>;
    fn respond_plan(&self, request_id: String, accepted: bool) -> Result<(), String>;
}

struct HubControl<'a> {
    hub: &'a AgentHub,
    local_id: LocalSessionId,
}

impl SessionControl for HubControl<'_> {
    fn send_prompt(&self, prompt: String) -> Result<(), String> {
        self.hub
            .send_prompt(self.local_id, prompt, Vec::new())
            .map_err(|err| err.to_string())
    }

    fn cancel_turn(&self) -> Result<(), String> {
        self.hub
            .cancel_turn(self.local_id)
            .map_err(|err| err.to_string())
    }

    fn respond_permission(&self, request_id: String, option_id: String) -> Result<(), String> {
        self.hub
            .respond_permission(self.local_id, request_id, option_id)
            .map_err(|err| err.to_string())
    }

    fn respond_plan(&self, request_id: String, accepted: bool) -> Result<(), String> {
        self.hub
            .respond_plan(self.local_id, request_id, accepted, None)
            .map_err(|err| err.to_string())
    }
}

/// Action returned after handling a single line of user input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputOutcome {
    Continue,
    Quit,
}

/// Starts a session in `spec.cwd`, streams replies, surfaces permission prompts, supports
/// `/cancel` and `/quit`, and shuts down cleanly on exit.
pub(crate) fn run_chat<R>(
    spec: SessionLaunchSpec,
    stdin: R,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), String>
where
    R: BufRead + Send + 'static,
{
    let provider_name = spec.provider.display_name();
    let cwd_display = spec.cwd.display().to_string();
    let model_note = spec
        .initial_model
        .clone()
        .unwrap_or_else(|| String::from("default"));
    let mut hub = AgentHub::new();
    let local_id = hub
        .spawn_session(spec)
        .map_err(|spawn_err| format!("failed to start {provider_name}: {spawn_err}"))?;

    let _ = writeln!(
        out,
        "Starting {provider_name} in {cwd_display} (model: {model_note}). Commands: /cancel, /quit"
    );
    let _ = out.flush();

    let (tx, rx) = mpsc::channel();
    spawn_event_forwarder(&hub, tx.clone());
    spawn_stdin_reader(stdin, tx);

    let mut state = CliSessionState::default();
    let control = HubControl {
        hub: &hub,
        local_id,
    };

    while let Ok(msg) = rx.recv() {
        match msg {
            LoopMessage::Agent(event) => {
                if let Err(io_err) = handle_event(&mut state, &event, out) {
                    let _ = writeln!(err, "error: failed to write output: {io_err}");
                    break;
                }
                if state.exited {
                    break;
                }
            }
            LoopMessage::Input(line) => {
                if handle_input_line(&mut state, &line, &control, out, err) == InputOutcome::Quit {
                    break;
                }
            }
            LoopMessage::Eof => break,
        }
    }

    hub.shutdown_all();
    Ok(())
}

fn spawn_event_forwarder(hub: &AgentHub, tx: mpsc::Sender<LoopMessage>) {
    let events = hub.event_receiver();
    let _ = thread::Builder::new()
        .name(String::from("creso-cli-events"))
        .spawn(move || {
            while let Ok(event) = events.recv_blocking() {
                if tx.send(LoopMessage::Agent(Box::new(event))).is_err() {
                    break;
                }
            }
        });
}

fn spawn_stdin_reader<R: BufRead + Send + 'static>(mut stdin: R, tx: mpsc::Sender<LoopMessage>) {
    let _ = thread::Builder::new()
        .name(String::from("creso-cli-stdin"))
        .spawn(move || {
            let mut buf = String::new();
            loop {
                buf.clear();
                match stdin.read_line(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = tx.send(LoopMessage::Eof);
                        break;
                    }
                    Ok(_) => {
                        let line = buf.trim_end_matches(['\r', '\n']).to_owned();
                        if tx.send(LoopMessage::Input(line)).is_err() {
                            break;
                        }
                    }
                }
            }
        });
}

fn handle_input_line(
    state: &mut CliSessionState,
    line: &str,
    control: &dyn SessionControl,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> InputOutcome {
    let trimmed = line.trim();
    if matches!(trimmed, "/quit" | "/exit") {
        if state.turn_active {
            let _ = control.cancel_turn();
        }
        return InputOutcome::Quit;
    }

    if trimmed == "/cancel" {
        if let Some(request) = state.pending_permission.take() {
            let deny_id = deny_option_id(&request.options);
            let _ = control.respond_permission(request.request_id, deny_id);
        }
        if let Some(request_id) = state.pending_plan_id.take() {
            let _ = control.respond_plan(request_id, false);
        }
        if let Err(msg) = control.cancel_turn() {
            let _ = writeln!(err, "error: failed to cancel turn: {msg}");
        } else {
            state.turn_active = false;
            let _ = writeln!(out, "[cancelled]");
            let _ = out.flush();
        }
        return InputOutcome::Continue;
    }

    if let Some(request) = state.pending_permission.clone() {
        let Some(reply) = parse_permission_choice(line, &request.options) else {
            let _ = write!(out, "Unrecognized choice. Enter an option number or 'n': ");
            let _ = out.flush();
            return InputOutcome::Continue;
        };
        let option_id = reply_option_id(reply, &request.options);
        state.pending_permission = None;
        if let Err(msg) = control.respond_permission(request.request_id, option_id) {
            let _ = writeln!(err, "error: failed to send permission reply: {msg}");
        }
        return InputOutcome::Continue;
    }

    if let Some(request_id) = state.pending_plan_id.clone() {
        let accepted = match trimmed.to_ascii_lowercase().as_str() {
            "y" | "yes" | "accept" => true,
            "" | "n" | "no" | "reject" => false,
            _ => {
                let _ = write!(out, "Please answer 'y' or 'n' [y/N]: ");
                let _ = out.flush();
                return InputOutcome::Continue;
            }
        };
        state.pending_plan_id = None;
        if let Err(msg) = control.respond_plan(request_id, accepted) {
            let _ = writeln!(err, "error: failed to send plan reply: {msg}");
        }
        return InputOutcome::Continue;
    }

    if trimmed.is_empty() {
        return InputOutcome::Continue;
    }

    if let Err(msg) = control.send_prompt(line.to_owned()) {
        let _ = writeln!(err, "error: failed to send prompt: {msg}");
    } else {
        state.turn_active = true;
    }
    InputOutcome::Continue
}

#[cfg(test)]
mod tests;
