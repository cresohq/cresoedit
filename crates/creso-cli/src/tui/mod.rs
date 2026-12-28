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
use creso_agents::delegation::{DelegationCall, start as start_delegation};
use creso_agents::{AgentEvent, AgentHub, AgentProfilesConfig, LocalSessionId, SessionLaunchSpec};
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures_util::StreamExt as _;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use creso_core::agent_delegation::AgentDelegationSettings;

use self::app::{AppAction, SessionMeta, TranscriptItem, TuiApp};
use self::picker::{PickerKind, PickerState};
use crate::delegation::{CliDelegationHost, CliSessionRecord, format_agents_summary};
use crate::mcp_bridge::{CliMcpBridge, IncomingDelegationCall, build_targets_payload};
use crate::switching::{
    HandoffKind, available_model_entries, available_profile_entries, available_provider_entries,
    build_switch_spec,
};

enum LoopMessage {
    Agent(Box<AgentEvent>),
    Delegation(IncomingDelegationCall),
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
pub(crate) fn run_tui(
    mut spec: SessionLaunchSpec,
    skip_permissions: bool,
    delegate: bool,
) -> Result<(), String> {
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

    let (tx, rx) = mpsc::channel();
    let cwd_path = spec.cwd.clone();
    let profiles = AgentProfilesConfig::load_read_only_default();
    let delegation_settings = creso_core::AppConfig::load_default_or_default()
        .config
        .agent_delegation;
    let initial_provider = spec.provider;
    let initial_profile_id = spec.profile.as_ref().map(|p| p.id.clone());

    let mcp_bridge = if delegate {
        let bridge = start_delegation_bridge(
            &cwd_path,
            initial_provider,
            &delegation_settings,
            &profiles,
            tx.clone(),
        )?;
        spec.mcp_servers.push(bridge.launch_server()?);
        Some(bridge)
    } else {
        None
    };

    let mut hub =
        AgentHub::new().with_global_instructions(creso_core::paths::global_instructions_path());
    let mut local_id = hub.spawn_session(spec).map_err(|spawn_err| {
        format!(
            "failed to start {}: {spawn_err}",
            meta.provider.display_name()
        )
    })?;
    spawn_signal_listener(tx.clone());
    spawn_event_forwarder(&hub, tx.clone());
    spawn_term_reader(tx.clone());
    spawn_ticker(tx);

    let mut delegation =
        CliDelegationHost::new(&mut hub, cwd_path.clone(), &profiles, delegation_settings);
    delegation.register_session(CliSessionRecord::primary(
        local_id,
        initial_provider,
        initial_profile_id,
        cwd_path.clone(),
        delegate,
    ));

    let guard = TerminalGuard::enter().map_err(|err| format!("failed to start TUI: {err}"))?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal =
        Terminal::new(backend).map_err(|err| format!("failed to initialize terminal: {err}"))?;

    let mut app = TuiApp::new(meta);
    app.skip_permissions = skip_permissions;
    if skip_permissions {
        app.items.push(TranscriptItem::Notice(String::from(
            crate::permissions::SKIP_PERMISSIONS_WARNING,
        )));
    }
    app.delegation_enabled = delegate;
    let user_quit = run_loop(
        &rx,
        &mut terminal,
        &mut app,
        &mut delegation,
        &mut local_id,
        mcp_bridge.as_ref(),
        &profiles,
        &cwd_path,
    );

    delegation.cancel_all_children(local_id);
    drop(mcp_bridge);
    drop(delegation);
    hub.shutdown_all();
    drop(terminal);
    drop(guard);

    if !user_quit && let Some(reason) = app.failure {
        return Err(reason);
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "main event loop coordinates terminal, app, delegation host, bridge, and session"
)]
fn run_loop(
    rx: &mpsc::Receiver<LoopMessage>,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut TuiApp,
    delegation: &mut CliDelegationHost<'_>,
    local_id: &mut LocalSessionId,
    mcp_bridge: Option<&CliMcpBridge>,
    profiles: &AgentProfilesConfig,
    cwd_path: &Path,
) -> bool {
    let mut pending_switch: Option<PendingSwitch> = None;
    let mut user_quit = false;

    loop {
        if let Err(err) = terminal.draw(|frame| render::render(frame, app)) {
            app.failure = Some(format!("draw error: {err}"));
            break;
        }
        let Ok(msg) = rx.recv() else {
            break;
        };
        let actions = match msg {
            LoopMessage::Agent(agent_event) => handle_loop_agent_event(
                app,
                delegation,
                *local_id,
                &mut pending_switch,
                &agent_event,
            ),
            LoopMessage::Delegation(call) => {
                let settings = delegation.settings.clone();
                start_delegation(
                    delegation,
                    DelegationCall {
                        project: cwd_path.to_path_buf(),
                        chat_id: String::from("cli-main"),
                        request: call.request,
                        settings,
                        reply: call.reply,
                    },
                );
                Vec::new()
            }
            LoopMessage::Term(Event::Key(key)) => app.handle_key(key),
            LoopMessage::Term(Event::Paste(text)) => {
                app.handle_paste(&text);
                Vec::new()
            }
            LoopMessage::Term(_) => Vec::new(),
            LoopMessage::Tick => {
                app.tick();
                delegation.poll_timers();
                app.active_subagents = delegation.active_children();
                Vec::new()
            }
            LoopMessage::Signal => {
                user_quit = true;
                vec![AppAction::Quit]
            }
        };

        let should_quit = dispatch_actions(
            actions,
            delegation,
            *local_id,
            &mut pending_switch,
            mcp_bridge,
            profiles,
            cwd_path,
            app,
        );
        finish_ready_switch(delegation, local_id, &mut pending_switch, app);
        app.active_subagents = delegation.active_children();
        if should_quit || app.exited {
            user_quit |= should_quit;
            break;
        }
    }
    user_quit
}

fn start_delegation_bridge(
    cwd_path: &Path,
    initial_provider: creso_agents::ProviderId,
    settings: &AgentDelegationSettings,
    profiles: &AgentProfilesConfig,
    tx: mpsc::Sender<LoopMessage>,
) -> Result<CliMcpBridge, String> {
    let (mcp_tx, mcp_rx) = mpsc::channel::<IncomingDelegationCall>();
    let _ = thread::Builder::new()
        .name(String::from("creso-tui-mcp"))
        .spawn(move || {
            while let Ok(call) = mcp_rx.recv() {
                if tx.send(LoopMessage::Delegation(call)).is_err() {
                    break;
                }
            }
        });
    let settings_for_list = settings.clone();
    let profiles_for_list = profiles.clone();
    CliMcpBridge::start(
        cwd_path,
        "cli-main",
        settings.timeout_secs(),
        mcp_tx,
        Arc::new(move || {
            build_targets_payload(
                &settings_for_list,
                &profiles_for_list,
                Some(initial_provider),
            )
        }),
    )
}

struct PendingSwitch {
    new_id: LocalSessionId,
    provider: creso_agents::ProviderId,
    profile_id: Option<String>,
    profile_label: String,
    model: String,
    handoff: HandoffKind,
    /// The new session's `Connected` event, once it arrived.
    connected: Option<Box<AgentEvent>>,
}

/// Moves the chat to a connected new session, once the current answer has ended.
fn finish_ready_switch(
    delegation: &mut CliDelegationHost<'_>,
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
    delegation.hub.close_session(old_id);
    delegation.sync_primary_session(old_id, done.new_id, done.provider, done.profile_id);
    app.history.mark_handoff(done.handoff);
    app.reset_for_switch(done.provider, done.profile_label, done.model);
    if let Some(event) = done.connected {
        delegation.handle_primary_event(done.new_id, &event);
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

fn handle_loop_agent_event(
    app: &mut TuiApp,
    delegation: &mut CliDelegationHost<'_>,
    local_id: LocalSessionId,
    pending_switch: &mut Option<PendingSwitch>,
    event: &AgentEvent,
) -> Vec<AppAction> {
    let ev_id = event_local_id(event);
    if let Some(pending) = pending_switch.as_mut()
        && ev_id == Some(pending.new_id)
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
                    delegation.hub.close_session(failed.new_id);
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
                    delegation.hub.close_session(failed.new_id);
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
    if let Some(id) = ev_id
        && id != local_id
    {
        if let Some(labeled) = delegation.handle_child_event(event) {
            return app.handle_agent_event(&labeled);
        }
        return Vec::new();
    }
    delegation.handle_primary_event(local_id, event);
    app.handle_agent_event(event)
}

#[expect(
    clippy::too_many_arguments,
    reason = "action dispatch coordinates delegation host, pending switch, MCP bridge, and app state"
)]
fn dispatch_actions(
    actions: Vec<AppAction>,
    delegation: &mut CliDelegationHost<'_>,
    local_id: LocalSessionId,
    pending_switch: &mut Option<PendingSwitch>,
    mcp_bridge: Option<&CliMcpBridge>,
    profiles: &AgentProfilesConfig,
    cwd: &Path,
    app: &mut TuiApp,
) -> bool {
    for action in actions {
        match action {
            AppAction::SendPrompt(prompt) => {
                if let Err(err) = delegation.hub.send_prompt(local_id, prompt, Vec::new()) {
                    app.items.push(TranscriptItem::Error(err.to_string()));
                } else {
                    delegation.set_primary_turn_running(local_id, true);
                }
            }
            AppAction::CancelTurn => {
                let _ = delegation.hub.cancel_turn(local_id);
                delegation.set_primary_turn_running(local_id, false);
                let stopped = delegation.cancel_all_children(local_id);
                if stopped > 0 {
                    app.items.push(TranscriptItem::Notice(format!(
                        "Cancelled {stopped} subagent run(s)."
                    )));
                }
            }
            AppAction::RespondPermission {
                request_id,
                option_id,
            } => respond_permission(delegation, cwd, local_id, request_id, option_id),
            AppAction::RespondPlan {
                request_id,
                accepted,
            } => {
                let _ = delegation
                    .hub
                    .respond_plan(local_id, request_id, accepted, None);
            }
            AppAction::LeavePlanMode => {
                let _ = delegation.hub.set_config_option(
                    local_id,
                    String::from("mode"),
                    String::from("agent"),
                );
            }
            AppAction::RefreshUsage => {
                let _ = delegation.hub.refresh_usage(local_id);
            }
            AppAction::OpenPicker(kind) => open_picker(kind, profiles, app),
            AppAction::SwitchProvider(provider) => {
                switch_session(
                    delegation.hub,
                    pending_switch,
                    mcp_bridge,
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
                    delegation.hub,
                    pending_switch,
                    mcp_bridge,
                    profiles,
                    cwd,
                    provider,
                    Some(&profile_name),
                    HandoffKind::Account,
                    app,
                );
            }
            AppAction::SwitchModel(model_id) => {
                switch_model(delegation.hub, local_id, &model_id, app);
            }
            AppAction::SetDelegation(enabled) => {
                set_delegation(delegation, local_id, enabled, mcp_bridge.is_some(), app);
            }
            AppAction::ShowAgents => {
                let rows = delegation.child_rows();
                let summary =
                    format_agents_summary(app.delegation_enabled, &rows, &delegation.settings);
                app.items.push(TranscriptItem::Notice(summary));
            }
            AppAction::Quit => return true,
        }
    }
    false
}

fn respond_permission(
    delegation: &mut CliDelegationHost<'_>,
    cwd: &Path,
    local_id: LocalSessionId,
    request_id: String,
    option_id: String,
) {
    if creso_agents::delegation::answer_routed_permission(
        delegation,
        cwd,
        local_id,
        &request_id,
        option_id.clone(),
    )
    .is_none()
    {
        delegation.settle_primary_permission(local_id, &request_id);
        let _ = delegation
            .hub
            .respond_permission(local_id, request_id, option_id);
    }
}

fn set_delegation(
    delegation: &mut CliDelegationHost<'_>,
    local_id: LocalSessionId,
    enabled: bool,
    has_bridge: bool,
    app: &mut TuiApp,
) {
    if enabled && !has_bridge {
        app.delegation_enabled = false;
        app.items.push(TranscriptItem::Notice(String::from(
            "Delegation tools are only attached at startup. Restart with `creso --delegate` to enable subagents.",
        )));
    } else if let Some(record) = delegation
        .sessions
        .iter_mut()
        .find(|s| s.local_id == local_id)
    {
        record.delegation.enabled = enabled;
    }
}

fn switch_model(hub: &AgentHub, local_id: LocalSessionId, model_id: &str, app: &mut TuiApp) {
    if !app.models.is_empty() && !app.models.iter().any(|m| m.id == model_id) {
        app.items.push(TranscriptItem::Error(format!(
            "Unknown model '{model_id}'."
        )));
    } else if let Err(err) =
        hub.set_config_option(local_id, String::from("model"), model_id.to_owned())
    {
        app.items.push(TranscriptItem::Error(err.to_string()));
    } else if !app.models.is_empty() {
        model_id.clone_into(&mut app.meta.model);
        app.items.push(TranscriptItem::Notice(format!(
            "Model switched to {model_id}."
        )));
    } else {
        app.items.push(TranscriptItem::Notice(format!(
            "Requested model change to {model_id}."
        )));
    }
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
    reason = "switch updates hub, pending switch, MCP bridge, app state, and handoff kind together"
)]
fn switch_session(
    hub: &mut AgentHub,
    pending_switch: &mut Option<PendingSwitch>,
    mcp_bridge: Option<&CliMcpBridge>,
    profiles: &AgentProfilesConfig,
    cwd: &Path,
    provider: creso_agents::ProviderId,
    profile_name: Option<&str>,
    handoff: HandoffKind,
    app: &mut TuiApp,
) {
    let mut spec = match build_switch_spec(profiles, cwd, provider, profile_name, None) {
        Ok(spec) => spec,
        Err(msg) => {
            app.items.push(TranscriptItem::Error(msg));
            return;
        }
    };
    if let Some(bridge) = mcp_bridge {
        match bridge.launch_server() {
            Ok(server) => spec.mcp_servers.push(server),
            Err(err) => {
                app.items.push(TranscriptItem::Error(format!(
                    "Failed to attach delegation tools for {}: {err}",
                    provider.display_name()
                )));
            }
        }
    }
    let profile_id = spec.profile.as_ref().map(|p| p.id.clone());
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
                profile_id,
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
