//! Interactive chat loop connecting `AgentHub` events, stdin commands, and termination signals.

use std::io::{BufRead, Write};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;

use async_signal::{Signal, Signals};
use creso_agents::{AgentEvent, AgentHub, LocalSessionId, SessionLaunchSpec};
use futures_util::StreamExt as _;

use crate::events::{CliSessionState, handle_event};
use crate::permissions::{deny_option_id, parse_permission_choice, reply_option_id};
use crate::prompts::PendingPrompt;

enum LoopMessage {
    Agent(Box<AgentEvent>),
    Input(String),
    Signal,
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

/// Starts a session in `spec.cwd`, loads global `AGENTS.md`, streams sanitized replies, queues
/// parallel permission prompts, handles `/cancel`, `/quit`, and Ctrl+C, and shuts down cleanly.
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
    let mut hub =
        AgentHub::new().with_global_instructions(creso_core::paths::global_instructions_path());
    let local_id = hub
        .spawn_session(spec)
        .map_err(|spawn_err| format!("failed to start {provider_name}: {spawn_err}"))?;

    let _ = writeln!(
        out,
        "Starting {provider_name} in {cwd_display} (model: {model_note}). Commands: /cancel, /quit"
    );
    let _ = out.flush();

    let (tx, rx) = mpsc::channel();
    spawn_signal_listener(tx.clone());
    spawn_event_forwarder(&hub, tx.clone());
    spawn_stdin_reader(stdin, tx);

    let mut state = CliSessionState::default();
    let control = HubControl {
        hub: &hub,
        local_id,
    };
    let mut user_quit = false;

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
                    user_quit = true;
                    break;
                }
            }
            LoopMessage::Signal => {
                user_quit = true;
                let _ = writeln!(out, "\n[interrupted — shutting down]");
                let _ = out.flush();
                if state.turn_active {
                    let _ = control.cancel_turn();
                }
                break;
            }
            LoopMessage::Eof => {
                user_quit = true;
                break;
            }
        }
    }

    hub.shutdown_all();
    if !user_quit && let Some(reason) = state.failure {
        return Err(reason);
    }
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

fn spawn_signal_listener(tx: mpsc::Sender<LoopMessage>) {
    #[cfg(unix)]
    let watched = [Signal::Term, Signal::Int];
    #[cfg(not(unix))]
    let watched = [Signal::Int];

    let Ok(mut signals) = Signals::new(watched) else {
        return;
    };
    let _ = thread::Builder::new()
        .name(String::from("creso-cli-signals"))
        .spawn(move || {
            let waker = Waker::from(Arc::new(ThreadUnparker(thread::current())));
            let mut cx = Context::from_waker(&waker);
            loop {
                match signals.poll_next_unpin(&mut cx) {
                    Poll::Ready(Some(Ok(_))) => {
                        let _ = tx.send(LoopMessage::Signal);
                        break;
                    }
                    Poll::Ready(Some(Err(_)) | None) => break,
                    Poll::Pending => thread::park(),
                }
            }
        });
}

struct ThreadUnparker(thread::Thread);

impl Wake for ThreadUnparker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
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
        while let Some(prompt) = state.prompts.pop() {
            let _ = match prompt {
                PendingPrompt::Permission(request) => {
                    let deny_id = deny_option_id(&request.options);
                    control.respond_permission(request.request_id, deny_id)
                }
                PendingPrompt::Plan(plan) => control.respond_plan(plan.request_id, false),
            };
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

    if let Some(prompt) = state.prompts.front() {
        let sent = match answer_prompt(prompt, trimmed, control) {
            Ok(sent) => sent,
            Err(hint) => {
                let _ = write!(out, "{hint}");
                let _ = out.flush();
                return InputOutcome::Continue;
            }
        };
        state.prompts.pop();
        if let Err(msg) = sent {
            let _ = writeln!(err, "error: failed to send reply: {msg}");
        }
        if let Some(next) = state.prompts.render_front() {
            let _ = write!(out, "{next}");
            let _ = out.flush();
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

/// Sends the user's answer to `prompt` and returns the send result.
///
/// Returns a hint as `Err` when the input is no valid answer, so the prompt stays open.
fn answer_prompt(
    prompt: &PendingPrompt,
    input: &str,
    control: &dyn SessionControl,
) -> Result<Result<(), String>, &'static str> {
    match prompt {
        PendingPrompt::Permission(request) => {
            let reply = parse_permission_choice(input, &request.options)
                .ok_or("Unrecognized choice. Enter an option number or 'n': ")?;
            let option_id = reply_option_id(reply, &request.options);
            Ok(control.respond_permission(request.request_id.clone(), option_id))
        }
        PendingPrompt::Plan(plan) => {
            let accepted = match input.to_ascii_lowercase().as_str() {
                "y" | "yes" | "accept" => true,
                "" | "n" | "no" | "reject" => false,
                _ => return Err("Please answer 'y' or 'n' [y/N]: "),
            };
            Ok(control.respond_plan(plan.request_id.clone(), accepted))
        }
    }
}

#[cfg(test)]
mod tests;
