//! Terminal lifecycle management and interactive TUI event loop.

pub(crate) mod app;
pub(crate) mod composer;
mod input;
mod markdown;
mod overlays;
pub(crate) mod picker;
mod popup;
mod prompt_keys;
pub(crate) mod render;
mod subagents;
mod suggest;
mod switch;
mod threads;
mod transcript;
mod wrap;

use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, mpsc};

use creso_agents::delegation::{DelegationCall, start as start_delegation};
use creso_agents::{AgentEvent, AgentHub, AgentProfilesConfig, LocalSessionId, SessionLaunchSpec};
use creso_projects::ProjectFile;
use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use creso_core::agent_delegation::AgentDelegationSettings;

use self::app::{AppAction, SessionMeta, TranscriptItem, TuiApp};
use self::subagents::{respond_permission, set_delegation, sync_subagents};
use self::switch::{
    PendingSwitch, finish_ready_switch, handle_loop_agent_event, refresh_choices, switch_session,
};
use crate::args::ChatOptions;
use crate::chat_settings::{ChatMode, ChatSettings, FULL_AUTO_WARNING};
use crate::delegation::{CliDelegationHost, CliSessionRecord, format_agents_summary};
use crate::mcp_bridge::{CliMcpBridge, IncomingDelegationCall, build_targets_payload};
use crate::switching::HandoffKind;
use crate::wording::for_terminal;

enum LoopMessage {
    Agent(Box<AgentEvent>),
    Delegation(IncomingDelegationCall),
    Term(Event),
    /// The project's files for the `@` suggestions.
    Files(Vec<ProjectFile>),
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
pub(crate) fn run_tui(mut spec: SessionLaunchSpec, opts: &ChatOptions) -> Result<(), String> {
    let (skip_permissions, delegate) = (opts.skip_permissions, opts.delegate);
    let meta = SessionMeta {
        provider: spec.provider,
        profile: spec
            .profile
            .as_ref()
            .map_or_else(|| String::from("default"), |p| p.label.clone()),
        model: spec.initial_model.clone(),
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
    if let Err(err) = threads::start(&hub, tx.clone()) {
        hub.shutdown_all();
        return Err(format!("failed to start the chat: {err}"));
    }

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

    let mode = opts.mode.unwrap_or(ChatMode::Ask);
    let mut app = TuiApp::new(meta);
    app.settings = ChatSettings::new(initial_provider, mode, opts.effort.clone());
    refresh_choices(&mut app, &profiles);
    if mode == ChatMode::FullAuto {
        app.notice(String::from(FULL_AUTO_WARNING));
    }
    app.skip_permissions = skip_permissions;
    if skip_permissions {
        app.items.push(TranscriptItem::Notice(String::from(
            crate::permissions::SKIP_PERMISSIONS_WARNING,
        )));
    }
    app.delegation_enabled = delegate;
    if delegate && !delegation.settings.is_active() {
        app.items.push(TranscriptItem::Notice(String::from(
            "No agent may be delegated to yet. Set this up with `cresocli config delegation`.",
        )));
    }
    let user_quit = run_loop(
        &rx,
        &tx,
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
    tx: &mpsc::Sender<LoopMessage>,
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
            LoopMessage::Files(files) => {
                app.set_files(files);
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

        let dispatch = |actions,
                        delegation: &mut CliDelegationHost<'_>,
                        id,
                        pending: &mut Option<PendingSwitch>,
                        app: &mut TuiApp| {
            dispatch_actions(
                actions, delegation, id, pending, mcp_bridge, profiles, cwd_path, tx, app,
            )
        };
        let mut should_quit = dispatch(actions, delegation, *local_id, &mut pending_switch, app);
        let mut follow_up = sync_subagents(app, delegation, *local_id);
        // After the requests that wait already, so the new mode does not answer them.
        follow_up.extend(app.apply_deferred_mode());
        should_quit |= dispatch(follow_up, delegation, *local_id, &mut pending_switch, app);
        let mut follow_up = finish_ready_switch(delegation, local_id, &mut pending_switch, app);
        follow_up.extend(app.refresh_suggestions());
        should_quit |= dispatch(follow_up, delegation, *local_id, &mut pending_switch, app);
        delegation.set_approval(app.settings.subagent_approval());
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
    threads::forward_delegation_calls(mcp_rx, tx)
        .map_err(|err| format!("failed to start delegation: {err}"))?;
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
    tx: &mpsc::Sender<LoopMessage>,
    app: &mut TuiApp,
) -> bool {
    for action in actions {
        match action {
            AppAction::SendPrompt(prompt) => {
                if let Err(err) = delegation.hub.send_prompt(local_id, prompt, Vec::new()) {
                    app.items
                        .push(TranscriptItem::Error(for_terminal(&err.to_string())));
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
            AppAction::OpenPicker(kind) => {
                refresh_choices(app, profiles);
                app.open_picker(kind);
            }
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
            AppAction::ChangeSettings(changes) => {
                for change in changes {
                    if let Err(err) = change.send(delegation.hub, local_id) {
                        app.items.push(TranscriptItem::Error(for_terminal(&err)));
                    }
                }
            }
            AppAction::ReadFiles => {
                threads::read_files(cwd.to_path_buf(), tx.clone())
                    .unwrap_or_else(|err| app.files_failed(&err));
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

#[cfg(test)]
mod tests;
