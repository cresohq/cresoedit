//! Terminal lifecycle management and interactive TUI event loop.

pub(crate) mod app;
pub(crate) mod composer;
mod overlays;
pub(crate) mod picker;
mod prompt_keys;
pub(crate) mod render;

use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::Duration;

use async_signal::{Signal, Signals};
use creso_agents::{AgentEvent, AgentHub, AgentProfilesConfig, LocalSessionId, SessionLaunchSpec};
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures_util::StreamExt as _;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use self::app::{AppAction, SessionMeta, TranscriptItem, TuiApp};
use self::picker::{PickerKind, PickerState};
use crate::switching::{
    HandoffKind, available_model_entries, available_profile_entries, available_provider_entries,
    build_switch_spec,
};

enum LoopMessage {
    Agent(Box<AgentEvent>),
    Term(Event),
    Signal,
    Tick,
}

/// RAII guard that restores the terminal when leaving the TUI.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableBracketedPaste, LeaveAlternateScreen);
        let _ = disable_raw_mode();
        let _ = stdout.flush();
    }
}

/// Runs the full-screen `ratatui` TUI in the current terminal.
pub(crate) fn run_tui(spec: SessionLaunchSpec, skip_permissions: bool) -> Result<(), String> {
    let meta = SessionMeta {
        provider: spec.provider,
        profile: spec
            .profile
            .as_ref()
            .map_or_else(|| String::from("default"), |p| p.label.clone()),
        model: spec
            .initial_model
            .clone()
            .unwrap_or_else(|| String::from("default")),
        cwd: spec.cwd.display().to_string(),
    };

    let cwd_path = spec.cwd.clone();
    let profiles = AgentProfilesConfig::load_read_only_default();
    let mut hub =
        AgentHub::new().with_global_instructions(creso_core::paths::global_instructions_path());
    let mut local_id = hub.spawn_session(spec).map_err(|spawn_err| {
        format!(
            "failed to start {}: {spawn_err}",
            meta.provider.display_name()
        )
    })?;

    let guard = TerminalGuard::enter().map_err(|err| format!("failed to start TUI: {err}"))?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal =
        Terminal::new(backend).map_err(|err| format!("failed to initialize terminal: {err}"))?;

    let (tx, rx) = mpsc::channel();
    spawn_signal_listener(tx.clone());
    spawn_event_forwarder(&hub, tx.clone());
    spawn_term_reader(tx.clone());
    spawn_ticker(tx);

    let mut app = TuiApp::new(meta);
    app.skip_permissions = skip_permissions;
    if skip_permissions {
        app.items.push(TranscriptItem::Notice(String::from(
            crate::permissions::SKIP_PERMISSIONS_WARNING,
        )));
    }
    let mut pending_switch: Option<PendingSwitch> = None;
    let mut user_quit = false;

    loop {
        if let Err(err) = terminal.draw(|frame| render::render(frame, &app)) {
            app.failure = Some(format!("draw error: {err}"));
            break;
        }
        let Ok(msg) = rx.recv() else {
            break;
        };
        let actions = match msg {
            LoopMessage::Agent(agent_event) => handle_agent_message(
                &mut hub,
                local_id,
                &mut pending_switch,
                &mut app,
                &agent_event,
            ),
            LoopMessage::Term(Event::Key(key)) => app.handle_key(key),
            LoopMessage::Term(Event::Paste(text)) => {
                app.handle_paste(&text);
                Vec::new()
            }
            LoopMessage::Term(_) => Vec::new(),
            LoopMessage::Tick => {
                app.tick();
                Vec::new()
            }
            LoopMessage::Signal => {
                user_quit = true;
                vec![AppAction::Quit]
            }
        };

        let should_quit = dispatch_actions(
            actions,
            &mut hub,
            local_id,
            &mut pending_switch,
            &profiles,
            &cwd_path,
            &mut app,
        );
        finish_ready_switch(&mut hub, &mut local_id, &mut pending_switch, &mut app);
        if should_quit || app.exited {
            user_quit |= should_quit;
            break;
        }
    }

    hub.shutdown_all();
    drop(terminal);
    drop(guard);

    if !user_quit && let Some(reason) = app.failure {
        return Err(reason);
    }
    Ok(())
}

struct PendingSwitch {
    new_id: LocalSessionId,
    provider: creso_agents::ProviderId,
    profile_label: String,
    model: String,
    handoff: HandoffKind,
    /// The new session's `Connected` event, once it arrived.
    connected: Option<Box<AgentEvent>>,
}

/// Moves the chat to a connected new session, once the current answer has ended.
fn finish_ready_switch(
    hub: &mut AgentHub,
    local_id: &mut LocalSessionId,
    pending_switch: &mut Option<PendingSwitch>,
    app: &mut TuiApp,
) {
    if app.is_busy() {
        return;
    }
    let Some(done) = pending_switch.take_if(|pending| pending.connected.is_some()) else {
        return;
    };
    let old_id = std::mem::replace(local_id, done.new_id);
    hub.close_session(old_id);
    app.history.mark_handoff(done.handoff);
    app.reset_for_switch(done.provider, done.profile_label, done.model);
    if let Some(event) = done.connected {
        app.handle_agent_event(&event);
    }
}

const fn event_local_id(event: &AgentEvent) -> Option<LocalSessionId> {
    match event {
        AgentEvent::Connected { local_id, .. }
        | AgentEvent::TextDelta { local_id, .. }
        | AgentEvent::ThinkingDelta { local_id, .. }
        | AgentEvent::ToolCallUpdated { local_id, .. }
        | AgentEvent::UsageUpdated { local_id, .. }
        | AgentEvent::AccountUpdated { local_id, .. }
        | AgentEvent::PermissionRequested { local_id, .. }
        | AgentEvent::PlanRequested { local_id, .. }
        | AgentEvent::TurnCompleted { local_id, .. }
        | AgentEvent::Error { local_id, .. }
        | AgentEvent::Exited { local_id, .. } => Some(*local_id),
        _ => None,
    }
}

fn handle_agent_message(
    hub: &mut AgentHub,
    local_id: LocalSessionId,
    pending_switch: &mut Option<PendingSwitch>,
    app: &mut TuiApp,
    event: &AgentEvent,
) -> Vec<AppAction> {
    if let Some(pending) = pending_switch.as_mut()
        && event_local_id(event) == Some(pending.new_id)
    {
        match event {
            AgentEvent::Connected { .. } => {
                pending.connected = Some(Box::new(event.clone()));
                if app.is_busy() {
                    app.items.push(TranscriptItem::Notice(format!(
                        "{} is ready. Switching once the current answer ends (Esc stops it).",
                        pending.provider.display_name()
                    )));
                }
                return Vec::new();
            }
            AgentEvent::Error { message, .. } => {
                if let Some(failed) = pending_switch.take() {
                    hub.close_session(failed.new_id);
                    app.items.push(TranscriptItem::Error(format!(
                        "Failed to switch to {}: {} (kept current session)",
                        failed.provider.display_name(),
                        crate::sanitize::sanitize_line(message)
                    )));
                }
                return Vec::new();
            }
            AgentEvent::Exited { .. } => {
                if let Some(failed) = pending_switch.take() {
                    hub.close_session(failed.new_id);
                    app.items.push(TranscriptItem::Error(format!(
                        "Failed to switch to {}: agent exited (kept current session)",
                        failed.provider.display_name()
                    )));
                }
                return Vec::new();
            }
            _ => return Vec::new(),
        }
    }
    if event_local_id(event).is_some_and(|id| id != local_id) {
        return Vec::new();
    }
    app.handle_agent_event(event)
}

fn dispatch_actions(
    actions: Vec<AppAction>,
    hub: &mut AgentHub,
    local_id: LocalSessionId,
    pending_switch: &mut Option<PendingSwitch>,
    profiles: &AgentProfilesConfig,
    cwd: &Path,
    app: &mut TuiApp,
) -> bool {
    for action in actions {
        match action {
            AppAction::SendPrompt(prompt) => {
                if let Err(err) = hub.send_prompt(local_id, prompt, Vec::new()) {
                    app.items.push(TranscriptItem::Error(err.to_string()));
                }
            }
            AppAction::CancelTurn => {
                let _ = hub.cancel_turn(local_id);
            }
            AppAction::RespondPermission {
                request_id,
                option_id,
            } => {
                let _ = hub.respond_permission(local_id, request_id, option_id);
            }
            AppAction::RespondPlan {
                request_id,
                accepted,
            } => {
                let _ = hub.respond_plan(local_id, request_id, accepted, None);
            }
            AppAction::LeavePlanMode => {
                let _ =
                    hub.set_config_option(local_id, String::from("mode"), String::from("agent"));
            }
            AppAction::RefreshUsage => {
                let _ = hub.refresh_usage(local_id);
            }
            AppAction::OpenPicker(kind) => open_picker(kind, profiles, app),
            AppAction::SwitchProvider(provider) => {
                switch_session(
                    hub,
                    pending_switch,
                    profiles,
                    cwd,
                    provider,
                    None,
                    HandoffKind::Provider,
                    app,
                );
            }
            AppAction::SwitchProfile(profile_name) => {
                let provider = app.meta.provider;
                switch_session(
                    hub,
                    pending_switch,
                    profiles,
                    cwd,
                    provider,
                    Some(&profile_name),
                    HandoffKind::Account,
                    app,
                );
            }
            AppAction::SwitchModel(model_id) => {
                if !app.models.is_empty() && !app.models.iter().any(|m| m.id == model_id) {
                    app.items.push(TranscriptItem::Error(format!(
                        "Unknown model '{model_id}'."
                    )));
                } else if let Err(err) =
                    hub.set_config_option(local_id, String::from("model"), model_id.clone())
                {
                    app.items.push(TranscriptItem::Error(err.to_string()));
                } else if !app.models.is_empty() {
                    app.meta.model.clone_from(&model_id);
                    app.items.push(TranscriptItem::Notice(format!(
                        "Model switched to {model_id}."
                    )));
                } else {
                    app.items.push(TranscriptItem::Notice(format!(
                        "Requested model change to {model_id}."
                    )));
                }
            }
            AppAction::Quit => return true,
        }
    }
    false
}

fn open_picker(kind: PickerKind, profiles: &AgentProfilesConfig, app: &mut TuiApp) {
    let items = match kind {
        PickerKind::Provider => available_provider_entries(profiles, app.meta.provider),
        PickerKind::Profile => {
            available_profile_entries(profiles, app.meta.provider, &app.meta.profile)
        }
        PickerKind::Model => available_model_entries(&app.models, &app.meta.model),
    };
    if items.is_empty() {
        app.items.push(TranscriptItem::Notice(String::from(
            "No options available yet for this picker.",
        )));
        return;
    }
    app.picker = Some(PickerState::new(kind, items));
}

#[expect(
    clippy::too_many_arguments,
    reason = "switch updates hub, active session id, app state, and handoff kind together"
)]
fn switch_session(
    hub: &mut AgentHub,
    pending_switch: &mut Option<PendingSwitch>,
    profiles: &AgentProfilesConfig,
    cwd: &Path,
    provider: creso_agents::ProviderId,
    profile_name: Option<&str>,
    handoff: HandoffKind,
    app: &mut TuiApp,
) {
    let spec = match build_switch_spec(profiles, cwd, provider, profile_name, None) {
        Ok(spec) => spec,
        Err(msg) => {
            app.items.push(TranscriptItem::Error(msg));
            return;
        }
    };
    let profile_label = spec
        .profile
        .as_ref()
        .map_or_else(|| String::from("default"), |p| p.label.clone());
    let model = spec
        .initial_model
        .clone()
        .unwrap_or_else(|| String::from("default"));
    match hub.spawn_session(spec) {
        Ok(new_id) => {
            if let Some(prev) = pending_switch.replace(PendingSwitch {
                new_id,
                provider,
                profile_label,
                model,
                handoff,
                connected: None,
            }) {
                hub.close_session(prev.new_id);
            }
            app.items.push(TranscriptItem::Notice(format!(
                "Connecting to {}… (keeping current session until connected)",
                provider.display_name()
            )));
        }
        Err(err) => {
            app.items.push(TranscriptItem::Error(format!(
                "Failed to switch to {}: {err}",
                provider.display_name()
            )));
        }
    }
}

fn spawn_event_forwarder(hub: &AgentHub, tx: mpsc::Sender<LoopMessage>) {
    let events = hub.event_receiver();
    let _ = thread::Builder::new()
        .name(String::from("creso-tui-events"))
        .spawn(move || {
            while let Ok(event) = events.recv_blocking() {
                if tx.send(LoopMessage::Agent(Box::new(event))).is_err() {
                    break;
                }
            }
        });
}

fn spawn_term_reader(tx: mpsc::Sender<LoopMessage>) {
    let _ = thread::Builder::new()
        .name(String::from("creso-tui-input"))
        .spawn(move || {
            while let Ok(event) = event::read() {
                if tx.send(LoopMessage::Term(event)).is_err() {
                    break;
                }
            }
        });
}

fn spawn_ticker(tx: mpsc::Sender<LoopMessage>) {
    let _ = thread::Builder::new()
        .name(String::from("creso-tui-tick"))
        .spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(120));
                if tx.send(LoopMessage::Tick).is_err() {
                    break;
                }
            }
        });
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
        .name(String::from("creso-tui-signals"))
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

#[cfg(test)]
mod tests;
