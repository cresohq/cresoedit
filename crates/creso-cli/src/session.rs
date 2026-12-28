//! Interactive chat loop connecting `AgentHub` events, stdin commands, and termination signals.

use std::io::{self, BufRead, Write};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;

use async_signal::{Signal, Signals};
use creso_agents::{AgentEvent, AgentHub, LocalSessionId, PLAN_CONTINUE_PROMPT, SessionLaunchSpec};
use futures_util::StreamExt as _;

use crate::args::ChatOptions;
use crate::chat_settings::{ChatMode, ChatSettings, FULL_AUTO_WARNING, SettingChange, mode_values};
use crate::commands::{CommandId, Input, classify};
use crate::events::{CliSessionState, flush_held, handle_event, show_front};
use crate::permissions::{
    SKIP_PERMISSIONS_WARNING, deny_option_id, parse_permission_choice, reply_option_id,
};
use crate::prompts::PendingPrompt;

enum LoopMessage {
    Agent(Box<AgentEvent>),
    Input(String),
    /// Why typed input could not be read.
    Unreadable(String),
    Signal,
    Eof,
}

/// Abstract session control operations so input/cancellation logic can be unit tested.
trait SessionControl {
    fn send_prompt(&self, prompt: String) -> Result<(), String>;
    fn cancel_turn(&self) -> Result<(), String>;
    fn respond_permission(&self, request_id: String, option_id: String) -> Result<(), String>;
    fn respond_plan(&self, request_id: String, accepted: bool) -> Result<(), String>;
    /// Switches a session in plan mode to the mode that carries plans out.
    fn leave_plan_mode(&self) -> Result<(), String>;
    /// Tells the agent about a new mode or effort.
    fn change_setting(&self, change: SettingChange) -> Result<(), String>;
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

    fn leave_plan_mode(&self) -> Result<(), String> {
        self.hub
            .set_config_option(self.local_id, String::from("mode"), String::from("agent"))
            .map_err(|err| err.to_string())
    }

    fn change_setting(&self, change: SettingChange) -> Result<(), String> {
        change.send(self.hub, self.local_id)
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
    opts: &ChatOptions,
) -> Result<(), String>
where
    R: BufRead + Send + 'static,
{
    let provider_name = spec.provider.display_name();
    let mode = opts.mode.unwrap_or(ChatMode::Ask);
    let mut state = CliSessionState::default();
    state.skip_permissions = opts.skip_permissions;
    state.settings = ChatSettings::new(spec.provider, mode, opts.effort.clone());
    state.cwd.clone_from(&spec.cwd);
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
        "Starting {provider_name} in {cwd_display} (model: {model_note}). Commands: /mode, /effort, /cancel, /quit"
    );
    let _ = out.flush();

    let (tx, rx) = mpsc::channel();
    spawn_signal_listener(tx.clone());
    let started = spawn_event_forwarder(&hub, tx.clone())
        .and_then(|()| spawn_stdin_reader(stdin, tx))
        .map_err(|thread_err| format!("failed to start the chat: {thread_err}"));
    if let Err(reason) = started {
        hub.shutdown_all();
        return Err(reason);
    }

    if opts.skip_permissions {
        let _ = writeln!(err, "{SKIP_PERMISSIONS_WARNING}");
        let _ = err.flush();
    }
    if mode == ChatMode::FullAuto {
        let _ = writeln!(err, "{FULL_AUTO_WARNING}");
        let _ = err.flush();
    }

    let control = HubControl {
        hub: &hub,
        local_id,
    };
    let mut user_quit = false;

    while let Ok(msg) = rx.recv() {
        match msg {
            LoopMessage::Agent(event) => {
                if let Err(io_err) = handle_event(&mut state, &event, out) {
                    state.failure = Some(format!("failed to write output: {io_err}"));
                    break;
                }
                for (request_id, option_id) in std::mem::take(&mut state.auto_approvals) {
                    if let Err(msg) = control.respond_permission(request_id, option_id) {
                        let _ = writeln!(err, "error: failed to send auto-approval: {msg}");
                    }
                }
                send_settings(&mut state, &control, err);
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
            LoopMessage::Unreadable(reason) => {
                let _ = writeln!(err, "[could not read input: {reason}]");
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
        continue_accepted_plan(&mut state, &control, err);
    }

    let _ = flush_held(&mut state, out);
    hub.shutdown_all();
    if !user_quit && let Some(reason) = state.failure {
        return Err(reason);
    }
    Ok(())
}

/// Tells the agent about changed settings, then sends the messages that waited for them.
fn send_settings(state: &mut CliSessionState, control: &dyn SessionControl, err: &mut dyn Write) {
    for change in std::mem::take(&mut state.changes) {
        if let Err(msg) = control.change_setting(change) {
            let _ = writeln!(err, "error: failed to change a setting: {msg}");
        }
    }
    if state.settings.holds_messages() {
        return;
    }
    for prompt in std::mem::take(&mut state.waiting) {
        if let Err(msg) = control.send_prompt(prompt) {
            state.turn_active = false;
            let _ = writeln!(err, "error: failed to send prompt: {msg}");
        }
    }
}

fn spawn_event_forwarder(hub: &AgentHub, tx: mpsc::Sender<LoopMessage>) -> io::Result<()> {
    let events = hub.event_receiver();
    thread::Builder::new()
        .name(String::from("creso-cli-events"))
        .spawn(move || {
            while let Ok(event) = events.recv_blocking() {
                if tx.send(LoopMessage::Agent(Box::new(event))).is_err() {
                    break;
                }
            }
        })
        .map(drop)
}

fn spawn_stdin_reader<R: BufRead + Send + 'static>(
    mut stdin: R,
    tx: mpsc::Sender<LoopMessage>,
) -> io::Result<()> {
    thread::Builder::new()
        .name(String::from("creso-cli-stdin"))
        .spawn(move || {
            let mut buf = String::new();
            loop {
                buf.clear();
                match stdin.read_line(&mut buf) {
                    Ok(0) => {
                        let _ = tx.send(LoopMessage::Eof);
                        break;
                    }
                    // The line that is not UTF-8 was read: the next one can be fine.
                    Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                        let reason = String::from("the line is not UTF-8 text and was not sent");
                        if tx.send(LoopMessage::Unreadable(reason)).is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(LoopMessage::Unreadable(err.to_string()));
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
        })
        .map(drop)
}

fn spawn_signal_listener(tx: mpsc::Sender<LoopMessage>) {
    #[cfg(unix)]
    let watched = [Signal::Term, Signal::Int, Signal::Hup];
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
        state.plan_accepted = false;
        state.waiting.clear();
        let _ = show_front(state, out);
        if let Err(msg) = control.cancel_turn() {
            let _ = writeln!(err, "error: failed to cancel turn: {msg}");
        } else {
            state.turn_active = false;
            let _ = writeln!(out, "[cancelled]");
            let _ = out.flush();
        }
        return InputOutcome::Continue;
    }

    if let Input::Command(command, value) = classify(trimmed, &[])
        && matches!(command.id, CommandId::Mode | CommandId::Effort)
    {
        let answer = change_setting(state, command.id, value).unwrap_or_else(|refusal| refusal);
        let _ = writeln!(out, "[{}] {answer}", command.name);
        // An open question stays open, whatever the new mode allows.
        let _ = show_front(state, out);
        send_settings(state, control, err);
        return InputOutcome::Continue;
    }

    if let Some(prompt) = state.prompts.front() {
        let (sent, plan_accepted) = match answer_prompt(prompt, trimmed, control) {
            Ok(answer) => answer,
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
        if plan_accepted {
            state.plan_accepted = true;
            if state.has_agent_mode
                && let Err(msg) = control.leave_plan_mode()
            {
                let _ = writeln!(err, "error: failed to leave plan mode: {msg}");
            }
        }
        let _ = show_front(state, out);
        return InputOutcome::Continue;
    }

    if trimmed.is_empty() {
        return InputOutcome::Continue;
    }

    if state.settings.holds_messages() {
        state.waiting.push(line.to_owned());
        state.turn_active = true;
    } else if let Err(msg) = control.send_prompt(line.to_owned()) {
        let _ = writeln!(err, "error: failed to send prompt: {msg}");
    } else {
        state.turn_active = true;
    }
    InputOutcome::Continue
}

/// Runs `/mode` or `/effort` and returns what to tell the user. Without a value, it lists them.
fn change_setting(
    state: &mut CliSessionState,
    command: CommandId,
    value: &str,
) -> Result<String, String> {
    let settings = &mut state.settings;
    if command == CommandId::Effort {
        if value.is_empty() {
            let efforts: Vec<&str> = settings
                .efforts()
                .iter()
                .map(|e| e.value.as_str())
                .collect();
            return Ok(settings.effort_value().map_or_else(
                || settings.no_efforts(),
                |current| format!("{current} (available: {})", efforts.join(", ")),
            ));
        }
        state.changes.extend(settings.set_effort(value)?);
        return Ok(settings.effort_value().map_or_else(
            || String::from("The effort is set once the agent is connected."),
            |effort| format!("now {effort}"),
        ));
    }
    let available = mode_values(&settings.modes());
    if value.is_empty() {
        let current = settings.mode().value();
        return Ok(format!("{current} (available: {available})"));
    }
    let mode = ChatMode::parse(value)
        .ok_or_else(|| format!("Unknown mode '{value}'. Available: {available}."))?;
    state.changes.extend(settings.set_mode(mode)?);
    Ok(if mode == ChatMode::FullAuto {
        String::from(FULL_AUTO_WARNING)
    } else {
        format!("now {}: the agent {}", mode.value(), mode.description())
    })
}

/// Starts the work on an accepted plan as soon as the planning turn has ended, like the app does.
fn continue_accepted_plan(
    state: &mut CliSessionState,
    control: &dyn SessionControl,
    err: &mut dyn Write,
) {
    if !state.plan_accepted || state.turn_active || state.prompts.front().is_some() {
        return;
    }
    state.plan_accepted = false;
    match control.send_prompt(PLAN_CONTINUE_PROMPT.to_owned()) {
        Ok(()) => state.turn_active = true,
        Err(msg) => {
            let _ = writeln!(err, "error: failed to start the plan: {msg}");
        }
    }
}

/// Sends the user's answer to `prompt` and returns the send result and whether it accepted a plan.
///
/// Returns a hint as `Err` when the input is no valid answer, so the prompt stays open.
fn answer_prompt(
    prompt: &PendingPrompt,
    input: &str,
    control: &dyn SessionControl,
) -> Result<(Result<(), String>, bool), &'static str> {
    match prompt {
        PendingPrompt::Permission(request) => {
            let reply = parse_permission_choice(input, &request.options)
                .ok_or("Unrecognized choice. Enter an option number or 'n': ")?;
            let option_id = reply_option_id(reply, &request.options);
            let sent = control.respond_permission(request.request_id.clone(), option_id);
            Ok((sent, false))
        }
        PendingPrompt::Plan(plan) => {
            let accepted = match input.to_ascii_lowercase().as_str() {
                "y" | "yes" | "accept" => true,
                "" | "n" | "no" | "reject" => false,
                _ => return Err("Please answer 'y' or 'n' [y/N]: "),
            };
            let sent = control.respond_plan(plan.request_id.clone(), accepted);
            Ok((sent, accepted))
        }
    }
}

#[cfg(test)]
mod tests;
