//! Delegated runs: a chat's agent hands a subtask to another allowed agent.
//!
//! The call arrives through CresoEdit's MCP server. The subagent runs as a hidden session in the same project folder with the chat's
//! approval mode and no MCP servers (so it cannot delegate again). Its tool calls show inside a
//! subagent block in the delegating chat, its permission prompts appear there labeled with the
//! agent, and its final answer goes back to the waiting tool call.
//!
//! Unused means free: no global exists and nothing runs until the first delegation call.

pub mod model;
mod routing;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use creso_agents::creso_mcp::delegation::{
    DelegateRequest, DelegationOutcome, DelegationStatus, ResolvedTarget, resolve_targets,
    select_target, subagent_prompt,
};
use creso_agents::{ApprovalMode, LocalSessionId, SessionLaunchSpec};
use creso_core::agent_delegation::AgentDelegationSettings;
use gpui_kit::{App, BorrowAppContext, Global};
use tracing::info;

pub use self::model::SessionDelegation;
use self::model::{ChildLink, DelegationBook, RunEntry};
pub use self::routing::ChildChange;
use super::AgentRegistry;
use super::cli_cache::SharedCliState;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// Delegated runs going on; created on the first delegation call.
#[derive(Debug, Default)]
pub struct Delegations {
    book: DelegationBook,
}

impl Global for Delegations {}

/// One `delegate_task` call from a chat's agent.
#[derive(Debug)]
pub struct DelegationCall {
    /// Project the calling chat belongs to.
    pub project: PathBuf,
    /// Calling chat.
    pub chat_id: String,
    /// The checked call arguments.
    pub request: DelegateRequest,
    /// Current delegation settings.
    pub settings: AgentDelegationSettings,
    /// Receives the result once the run ends.
    pub reply: mpsc::SyncSender<DelegationOutcome>,
}

/// What a new run needs from the delegating chat.
struct ParentInfo {
    cwd: PathBuf,
    full_auto: bool,
    run_env: Vec<(String, String)>,
}

/// What `event` may change in a delegating chat, checked only while delegated runs exist.
pub(super) fn child_change(event: &creso_agents::AgentEvent, cx: &App) -> Option<ChildChange> {
    if cx
        .try_global::<Delegations>()
        .is_none_or(|d| d.book.running() == 0)
    {
        return None;
    }
    match event {
        creso_agents::AgentEvent::ToolCallUpdated { tool_call, .. } => {
            Some(ChildChange::ToolCall(tool_call.call_id.clone()))
        }
        creso_agents::AgentEvent::PermissionRequested { .. } => Some(ChildChange::Permission),
        _ => None,
    }
}

impl AgentRegistry {
    /// The targets a chat could delegate to right now.
    #[must_use]
    pub fn delegation_targets(settings: &AgentDelegationSettings, cx: &App) -> Vec<ResolvedTarget> {
        cx.try_global::<SharedAgentProfiles>()
            .map_or_default(|profiles| resolve_targets(settings, &profiles.config))
    }

    /// Whether the user turned delegation on for chat `chat_id` of `project`.
    #[must_use]
    pub fn chat_delegation_enabled(project: &Path, chat_id: &str, cx: &App) -> bool {
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&normalize_workspace_path(project)))
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .is_some_and(|session| session.delegation.enabled)
    }

    /// Turns delegation on or off for one chat. An idle connected chat is parked so its next
    /// message reconnects with (or without) the delegation tools.
    pub fn set_chat_delegation(cwd: &Path, local_id: LocalSessionId, enabled: bool, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(session) = reg
                .workspaces
                .get_mut(&canonical)
                .and_then(|rt| rt.session_mut(local_id))
                .filter(|session| !session.ephemeral && session.delegation.enabled != enabled)
            else {
                return;
            };
            session.delegation.enabled = enabled;
            reg.persist_live_session_inner(&canonical, local_id, cx);
        });
        Self::notify_workspace_windows(&canonical, cx);
    }

    /// Before chat session `local_id` gets a prompt: closes its CLI when it started with other
    /// delegation tools than the chat now wants, so connecting it again brings the right ones.
    /// Only an idle chat that loses nothing by reconnecting is closed.
    pub(in crate::agent_registry) fn close_if_delegation_changed(
        canonical: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        let active = crate::host::config(cx).is_some_and(|c| c.agent_delegation.is_active());
        let chat_id = cx.update_global::<Self, _>(|reg, _| {
            let runtime = reg.workspaces.get(canonical)?;
            let chat_id = runtime
                .session(local_id)
                .filter(|session| model::delegation_restart_due(session, active))?
                .chat_id
                .clone();
            reg.close_hub_session(local_id);
            let session = reg.workspaces.get_mut(canonical)?.session_mut(local_id)?;
            session.mark_parked();
            info!(local_id, "Reconnecting agent chat for its delegation tools");
            Some(chat_id)
        });
        if let Some(chat_id) = chat_id {
            crate::host::revoke_chat(canonical, &chat_id, cx);
        }
    }

    /// Starts a delegated run for `call`; its reply channel gets the result when the run ends,
    /// or at once when the call is refused.
    pub fn start_delegation(call: DelegationCall, cx: &mut App) {
        let reply = call.reply.clone();
        if let Err(outcome) = Self::try_start_delegation(call, cx) {
            let _ = reply.try_send(*outcome);
        }
    }

    fn try_start_delegation(
        call: DelegationCall,
        cx: &mut App,
    ) -> Result<(), Box<DelegationOutcome>> {
        let DelegationCall {
            project,
            chat_id,
            request,
            settings,
            reply,
        } = call;
        if !settings.is_active() {
            return Err(Box::new(DelegationOutcome::rejected(
                "Delegation is turned off in Settings → Agents → Delegation.",
            )));
        }
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(Box::new(DelegationOutcome::rejected(
                "Agent registry unavailable.",
            )));
        }
        let canonical = normalize_workspace_path(&project);
        let parent = Self::delegating_parent(&canonical, &chat_id, cx)?;
        let running = cx
            .try_global::<Delegations>()
            .map_or(0, |d| d.book.running());
        let can_start = cx
            .try_global::<Delegations>()
            .is_none_or(|d| d.book.can_start(settings.max_parallel));
        if !can_start {
            return Err(Box::new(DelegationOutcome::rejected(format!(
                "{running} delegated subagents are already running (limit {}). Wait for one to finish.",
                settings.max_parallel
            ))));
        }
        let targets = Self::delegation_targets(&settings, cx);
        let target = select_target(&targets, &request)
            .map_err(|error| Box::new(DelegationOutcome::rejected(error)))?
            .clone();
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        let Some(binary) = SharedCliState::resolve_binary(target.provider, &profiles, cx) else {
            return Err(Box::new(DelegationOutcome::failed(
                &target,
                format!(
                    "{} CLI is not installed — install it in Settings → Providers.",
                    target.provider.display_name()
                ),
            )));
        };
        // The subagent never gets broader rights than the chat that delegated to it.
        let approval_mode = if parent.full_auto {
            ApprovalMode::AutoApprove
        } else {
            profiles.approval_mode_for_workspace(&canonical)
        };
        let spec = SessionLaunchSpec {
            provider: target.provider,
            binary,
            profile: target.profile.clone(),
            cwd: parent.cwd.clone(),
            resume_remote_id: None,
            initial_model: target.model.clone(),
            initial_config: BTreeMap::new(),
            approval_mode,
            codex_network_access: parent.full_auto || profiles.codex_network_access,
            oneshot_text: false,
            unattended: parent.full_auto,
            extra_env: crate::host::agent_launch_env(cx, &canonical, &parent.run_env),
            restore_cwd: None,
            // No MCP servers: a subagent cannot delegate further.
            mcp_servers: Vec::new(),
        };
        let agent = target.label();
        let timeout = Duration::from_secs(settings.timeout_secs());
        let run_id = cx.default_global::<Delegations>().book.next_run_id();
        let (child, launch_call_id) = Self::spawn_delegated_session(
            &canonical, &chat_id, run_id, spec, &target, &request, parent, cx,
        )
        .map_err(|error| Box::new(DelegationOutcome::failed(&target, error)))?;
        info!(run_id, child, agent = %agent, "Started delegated subagent");
        Self::schedule_delegation_timeout(run_id, timeout, cx);
        cx.update_global::<Delegations, _>(|delegations, _| {
            delegations.book.insert(RunEntry {
                run_id,
                child,
                project: canonical.clone(),
                parent_chat_id: chat_id,
                launch_call_id,
                target,
                reply: Some(reply),
            });
        });
        Self::notify_workspace_windows(&canonical, cx);
        Self::ensure_working_timer_running(cx);
        Ok(())
    }

    fn delegating_parent(
        canonical: &Path,
        chat_id: &str,
        cx: &App,
    ) -> Result<ParentInfo, Box<DelegationOutcome>> {
        let session = cx
            .global::<Self>()
            .workspaces
            .get(canonical)
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .ok_or_else(|| {
                Box::new(DelegationOutcome::rejected(
                    "The delegating chat is not open.",
                ))
            })?;
        if !session.delegation.enabled {
            return Err(Box::new(DelegationOutcome::rejected(
                "Delegation is turned off for this chat.",
            )));
        }
        if session.delegation.child.is_some() || session.target.is_some() {
            return Err(Box::new(DelegationOutcome::rejected(
                "This chat cannot delegate subtasks.",
            )));
        }
        Ok(ParentInfo {
            cwd: session.cwd.clone(),
            full_auto: session.full_auto,
            run_env: session.run_env.clone(),
        })
    }

    /// Starts the hidden session and adds the run's block to the delegating chat. Returns the
    /// session id and the block's call id.
    #[expect(
        clippy::too_many_arguments,
        reason = "one call site that passes the parts of a run it just checked"
    )]
    fn spawn_delegated_session(
        canonical: &Path,
        chat_id: &str,
        run_id: u64,
        spec: SessionLaunchSpec,
        target: &ResolvedTarget,
        request: &DelegateRequest,
        parent: ParentInfo,
        cx: &mut App,
    ) -> Result<(LocalSessionId, String), String> {
        let agent = target.label();
        cx.update_global::<Self, _>(|reg, _| {
            let local_id = reg.hub.spawn_session(spec).map_err(|err| {
                format!("Failed to start {}: {err}", target.provider.display_name())
            })?;
            let runtime = reg.ensure_workspace_mut(canonical, false);
            let child_chat_id = runtime.alloc_chat_id(target.provider);
            let info = model::launch_info(&agent, &request.title, &request.task);
            let launch_call_id = runtime
                .sessions
                .iter_mut()
                .find(|s| !s.ephemeral && s.chat_id == chat_id)
                .map_or_else(
                    || format!("{}{run_id}", model::LAUNCH_PREFIX),
                    |session| add_launch(session, run_id, info, &request.task),
                );
            let mut state = AgentSessionState::new(
                local_id,
                child_chat_id,
                parent.cwd,
                target.provider,
                target.profile.as_ref(),
                target.model.clone(),
                request.title.clone(),
            );
            state.ephemeral = true;
            state.full_auto = parent.full_auto;
            state.run_env = parent.run_env;
            state.delegation.child = Some(ChildLink {
                run_id,
                parent_chat_id: chat_id.to_owned(),
                launch_call_id: launch_call_id.clone(),
                agent,
            });
            state
                .prompt_queue
                .enqueue(subagent_prompt(&request.task), Vec::new());
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical.to_path_buf());
            Ok((local_id, launch_call_id))
        })
    }

    fn schedule_delegation_timeout(run_id: u64, timeout: Duration, cx: &App) {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(timeout).await;
            cx.update(|cx| {
                Self::finish_delegation(
                    run_id,
                    DelegationStatus::TimedOut,
                    Some(format!(
                        "The subagent ran longer than the time limit ({} min) and was stopped.",
                        timeout.as_secs() / 60
                    )),
                    cx,
                );
            });
        })
        .detach();
    }

    /// Ends run `run_id`: shows the result on its block, answers the waiting call, and closes
    /// the subagent's session and process. Does nothing when the run already ended.
    pub fn finish_delegation(
        run_id: u64,
        status: DelegationStatus,
        error: Option<String>,
        cx: &mut App,
    ) {
        let Some(entry) = cx
            .try_global::<Delegations>()
            .is_some()
            .then(|| cx.update_global::<Delegations, _>(|d, _| d.book.take(run_id)))
            .flatten()
        else {
            return;
        };
        let result = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&entry.project))
            .and_then(|runtime| runtime.session(entry.child))
            .map_or_else(Default::default, |child| {
                model::child_result(&child.messages, &child.cwd)
            });
        let outcome = model::outcome(&entry.target, status, result, error);
        info!(run_id, status = status.as_str(), "Delegated subagent ended");
        Self::show_delegation_end(&entry, &outcome, cx);
        Self::discard_ephemeral_session(entry.child, cx);
        if let Some(reply) = entry.reply {
            let _ = reply.try_send(outcome);
        }
        Self::notify_workspace_windows(&entry.project, cx);
    }

    fn show_delegation_end(entry: &RunEntry, outcome: &DelegationOutcome, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(runtime) = reg.workspaces.get_mut(&entry.project) else {
                return;
            };
            let Some(parent) = runtime
                .sessions
                .iter_mut()
                .find(|s| !s.ephemeral && s.chat_id == entry.parent_chat_id)
            else {
                return;
            };
            model::finish_launch(&mut parent.messages, &entry.launch_call_id, outcome);
            routing::clear_routed_permission(parent, entry.child);
            let parent_id = parent.local_id;
            reg.persist_live_session_inner(&entry.project, parent_id, cx);
        });
    }
}

/// Adds the run's block to the delegating chat: its agent's own `delegate_task` call when the
/// chat shows it, otherwise a call of CresoEdit's own. Returns the block's call id.
fn add_launch(
    session: &mut AgentSessionState,
    run_id: u64,
    info: creso_agents::SubagentInfo,
    task: &str,
) -> String {
    if let Some(call_id) = model::claim_parent_call(&mut session.messages, &info, task) {
        return call_id;
    }
    let launch = model::synthetic_launch(run_id, info);
    let call_id = launch.call_id.clone();
    if let Some(message) = session.ensure_streaming_assistant() {
        message.tool_calls.push(launch);
    }
    call_id
}
