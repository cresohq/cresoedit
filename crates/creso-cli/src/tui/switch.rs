//! Switching the chat to another provider or account, and which session an event belongs to.

use std::path::Path;

use creso_agents::{
    AgentEvent, AgentHub, AgentProfilesConfig, LocalSessionId, ProviderId, is_setting_error,
};

use super::app::{AppAction, TranscriptItem, TuiApp};
use super::input::Choices;
use crate::delegation::CliDelegationHost;
use crate::mcp_bridge::CliMcpBridge;
use crate::sanitize::sanitize_line;
use crate::switching::{
    HandoffKind, available_profile_entries, available_provider_entries, build_switch_spec,
};
use crate::wording::for_terminal;

/// A new session that takes over the chat once it is connected and the current answer ended.
pub(super) struct PendingSwitch {
    pub(super) new_id: LocalSessionId,
    pub(super) provider: ProviderId,
    pub(super) profile_id: Option<String>,
    pub(super) profile_label: String,
    pub(super) model: Option<String>,
    pub(super) handoff: HandoffKind,
    /// What the new session reported so far, starting with its `Connected` event. The chat
    /// sees it once it is switched.
    pub(super) events: Vec<AgentEvent>,
}

/// Moves the chat to a connected new session, once the current answer has ended.
pub(super) fn finish_ready_switch(
    delegation: &mut CliDelegationHost<'_>,
    local_id: &mut LocalSessionId,
    pending_switch: &mut Option<PendingSwitch>,
    app: &mut TuiApp,
) -> Vec<AppAction> {
    if app.is_busy() {
        return Vec::new();
    }
    let Some(done) = pending_switch.take_if(|pending| !pending.events.is_empty()) else {
        return Vec::new();
    };
    let old_id = std::mem::replace(local_id, done.new_id);
    delegation.hub.close_session(old_id);
    delegation.sync_primary_session(old_id, done.new_id, done.provider, done.profile_id);
    app.history.mark_handoff(done.handoff);
    app.reset_for_switch(done.provider, done.profile_label, done.model);
    refresh_choices(app, delegation.profiles);
    let mut actions = Vec::new();
    for event in &done.events {
        delegation.handle_primary_event(done.new_id, event);
        actions.extend(app.handle_agent_event(event));
    }
    actions
}

/// Looks up the providers and accounts the user can switch to.
pub(super) fn refresh_choices(app: &mut TuiApp, profiles: &AgentProfilesConfig) {
    let provider = app.meta.provider;
    app.choices = Choices {
        providers: available_provider_entries(profiles, provider),
        profiles: available_profile_entries(profiles, provider, &app.meta.profile),
    };
    app.suggest.outdated();
}

/// The session `event` comes from. Names every event, so none can reach the wrong chat.
const fn event_local_id(event: &AgentEvent) -> LocalSessionId {
    match event {
        AgentEvent::Connected { local_id, .. }
        | AgentEvent::SteerFinished { local_id, .. }
        | AgentEvent::TitleUpdated { local_id, .. }
        | AgentEvent::TextDelta { local_id, .. }
        | AgentEvent::ThinkingDelta { local_id, .. }
        | AgentEvent::ToolCallUpdated { local_id, .. }
        | AgentEvent::PermissionRequested { local_id, .. }
        | AgentEvent::PlanRequested { local_id, .. }
        | AgentEvent::TodosUpdated { local_id, .. }
        | AgentEvent::AcpPlanUpdated { local_id, .. }
        | AgentEvent::ConfigOptionsUpdated { local_id, .. }
        | AgentEvent::CommandsUpdated { local_id, .. }
        | AgentEvent::UsageUpdated { local_id, .. }
        | AgentEvent::AccountUpdated { local_id, .. }
        | AgentEvent::CodexCheckpointRecorded { local_id, .. }
        | AgentEvent::AutonomousTurnStarted { local_id, .. }
        | AgentEvent::BackgroundTaskUpdated { local_id, .. }
        | AgentEvent::WakeupChanged { local_id, .. }
        | AgentEvent::TurnCompleted { local_id, .. }
        | AgentEvent::Error { local_id, .. }
        | AgentEvent::Exited { local_id, .. } => *local_id,
    }
}

pub(super) fn handle_loop_agent_event(
    app: &mut TuiApp,
    delegation: &mut CliDelegationHost<'_>,
    local_id: LocalSessionId,
    pending_switch: &mut Option<PendingSwitch>,
    event: &AgentEvent,
) -> Vec<AppAction> {
    let from = event_local_id(event);
    if let Some(pending) = pending_switch.take_if(|pending| pending.new_id == from) {
        *pending_switch = handle_new_session_event(app, delegation, pending, event);
        return Vec::new();
    }
    if from != local_id {
        delegation.handle_child_event(event);
        return Vec::new();
    }
    delegation.handle_primary_event(local_id, event);
    app.handle_agent_event(event)
}

/// Keeps what the new session reports. Returns `None` when it failed.
fn handle_new_session_event(
    app: &mut TuiApp,
    delegation: &mut CliDelegationHost<'_>,
    mut pending: PendingSwitch,
    event: &AgentEvent,
) -> Option<PendingSwitch> {
    let name = pending.provider.display_name();
    let reason = match event {
        // The session itself is fine; the chat shows the error once it is switched.
        AgentEvent::Error { message, .. }
            if is_setting_error(message) && !pending.events.is_empty() =>
        {
            pending.events.push(event.clone());
            return Some(pending);
        }
        AgentEvent::Error { message, .. } => sanitize_line(&for_terminal(message)),
        AgentEvent::Exited { .. } => String::from("agent exited"),
        _ => {
            if matches!(event, AgentEvent::Connected { .. }) {
                if app.is_busy() {
                    app.notice(format!(
                        "{name} is ready. Switching once the current answer ends (Esc stops it)."
                    ));
                }
                // Nothing counts as reported before the connection.
                pending.events.clear();
                pending.events.push(event.clone());
            } else if !pending.events.is_empty() {
                pending.events.push(event.clone());
            }
            return Some(pending);
        }
    };
    delegation.hub.close_session(pending.new_id);
    app.items.push(TranscriptItem::Error(format!(
        "Failed to switch to {name}: {reason} (kept current session)"
    )));
    None
}

#[expect(
    clippy::too_many_arguments,
    reason = "switch updates hub, pending switch, MCP bridge, app state, and handoff kind together"
)]
pub(super) fn switch_session(
    hub: &mut AgentHub,
    pending_switch: &mut Option<PendingSwitch>,
    mcp_bridge: Option<&CliMcpBridge>,
    profiles: &AgentProfilesConfig,
    cwd: &Path,
    provider: ProviderId,
    profile_name: Option<&str>,
    handoff: HandoffKind,
    app: &mut TuiApp,
) {
    let approval = app.settings.approval();
    let mut spec = match build_switch_spec(profiles, cwd, provider, profile_name, None, approval) {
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
    let model = spec.initial_model.clone();
    match hub.spawn_session(spec) {
        Ok(new_id) => {
            if let Some(prev) = pending_switch.replace(PendingSwitch {
                new_id,
                provider,
                profile_id,
                profile_label,
                model,
                handoff,
                events: Vec::new(),
            }) {
                hub.close_session(prev.new_id);
            }
            app.notice(format!(
                "Connecting to {}… (keeping current session until connected)",
                provider.display_name()
            ));
        }
        Err(err) => {
            app.items.push(TranscriptItem::Error(format!(
                "Failed to switch to {}: {}",
                provider.display_name(),
                for_terminal(&err.to_string())
            )));
        }
    }
}
