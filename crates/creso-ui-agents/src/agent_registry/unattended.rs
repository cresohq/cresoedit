//! Chats started by features instead of the user (Creso Pilot runs, agent PR reviews), and
//! callbacks for when their turn ends.
//!
//! An unattended chat lives in the project's runtime, so it shows in the agent panel and the
//! Remote Companion like any other chat, but its CLI runs in `run_cwd` (e.g. an issue worktree)
//! with full-auto approvals and optional extra environment variables.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::context::{Cx, ReadCx};
use creso_agents::{
    AgentRunState, ApprovalMode, ChatMessageRole, LocalSessionId, ProviderId, SessionLaunchSpec,
    WAKEUP_GRACE,
};
use tracing::info;

use super::AgentRegistry;
use super::cli_cache::SharedCliState;
use super::commands::CreatedChat;
use super::delegation::RunHost;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use watchers::WatcherMap;

/// How a watched chat's turn ended.
#[derive(Debug, Clone)]
pub struct TurnEnd {
    /// The provider answered without an error.
    pub ok: bool,
    /// The user stopped the turn.
    pub cancelled: bool,
    /// Error text when the turn failed or the CLI exited.
    pub error: Option<String>,
    /// Text of the last assistant message.
    pub final_text: String,
    /// Unix time until which the account's quota is used up, when known.
    pub limited_until: Option<u64>,
}

type TurnCallback = Box<dyn FnOnce(TurnEnd, &mut Cx<'_>)>;

struct TurnWatcher {
    callback: TurnCallback,
    /// Creso Pilot runs its own usage-limit retry/fallback machine instead of ordinary chat
    /// wait-and-`continue`.
    handles_usage_limit: bool,
}

/// One-shot callbacks keyed by canonical project and chat id (chat ids are only unique per
/// project). Only exists once a feature registered a watcher.
#[derive(Default)]
pub struct TurnWatchers(WatcherMap<TurnWatcher>);

impl std::fmt::Debug for TurnWatchers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TurnWatchers")
            .finish_non_exhaustive()
    }
}

/// Parameters of an unattended chat.
pub struct UnattendedChat<'a> {
    /// Project whose agent panel shows the chat.
    pub project: &'a Path,
    /// Folder the CLI runs in.
    pub run_cwd: PathBuf,
    /// Agent CLI.
    pub provider: ProviderId,
    /// Account profile (`None` = active profile).
    pub profile_id: Option<&'a str>,
    /// Model (`None` = preferred model).
    pub model: Option<String>,
    /// Start config such as the thinking level (`None` = the workspace's preferred config, see
    /// [`AgentRegistry::preferred_config`]).
    pub initial_config: Option<BTreeMap<String, String>>,
    /// First prompt.
    pub prompt: String,
    /// Chat title.
    pub title: String,
    /// Run without permission prompts.
    pub full_auto: bool,
    /// Extra environment for the CLI.
    pub env: Vec<(String, String)>,
}

impl std::fmt::Debug for UnattendedChat<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UnattendedChat")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

const PROVIDER_DISABLED: creso_i18n::Key = creso_i18n::Key::with_values(
    "agents.unattended.is_disabled_in_settings_providers",
    &["provider"],
);
const CLI_NOT_INSTALLED: creso_i18n::Key =
    creso_i18n::Key::with_values("agents.unattended.cli_is_not_installed", &["provider"]);

/// Whether [`AgentRegistry::create_unattended_chat`] failed with `err` because `provider` is
/// disabled or its CLI is missing.
#[must_use]
pub fn is_provider_unavailable(provider: ProviderId, err: &str) -> bool {
    [PROVIDER_DISABLED, CLI_NOT_INSTALLED]
        .iter()
        .any(|key| key.matches_with(err, &[("provider", &provider.display_name())]))
}

impl AgentRegistry {
    /// Starts an unattended chat and queues its first prompt.
    ///
    /// # Errors
    /// Returns an error if the registry or provider is unavailable, or the CLI fails to start.
    pub fn create_unattended_chat(
        chat: UnattendedChat<'_>,
        cx: &mut Cx<'_>,
    ) -> Result<CreatedChat, String> {
        let Some(profiles) = cx.profiles().cloned().filter(|_| cx.has_global::<Self>()) else {
            return Err(String::from(tr!(
                "agents.shared.agent_registry_unavailable"
            )));
        };
        let provider = chat.provider;
        if !profiles.is_provider_enabled(provider) {
            return Err(PROVIDER_DISABLED.format(&[("provider", &provider.display_name())]));
        }
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return Err(CLI_NOT_INSTALLED.format(&[("provider", &provider.display_name())]));
        };
        let canonical_cwd = Self::startable_path(chat.project, cx)?;
        let profile = chat
            .profile_id
            .and_then(|id| profiles.profile_by_id(id))
            .or_else(|| profiles.active_profile(provider))
            .cloned();
        let initial_model = chat.model.filter(|m| !m.trim().is_empty()).or_else(|| {
            profiles
                .preferred_model_for_workspace(&canonical_cwd, provider)
                .map(ToOwned::to_owned)
        });
        let approval_mode = if chat.full_auto {
            ApprovalMode::AutoApprove
        } else {
            profiles.approval_mode_for_workspace(&canonical_cwd)
        };
        let mut spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: chat.run_cwd.clone(),
            resume_remote_id: None,
            initial_model: initial_model.clone(),
            initial_config: chat.initial_config.unwrap_or_else(|| {
                profiles.preferred_config_for_workspace(&canonical_cwd, provider)
            }),
            approval_mode,
            codex_network_access: chat.full_auto || profiles.codex_network_access,
            oneshot_text: false,
            access: creso_agents::SessionAccess::for_chat(chat.full_auto),
            extra_env: cx.launch_environment(&canonical_cwd, &chat.env),
            restore_cwd: None,
            mcp_servers: Vec::new(),
            system_instructions: None,
        };
        let chat_id = cx.update_global::<Self, _>(|reg, _| {
            reg.ensure_workspace_mut(&canonical_cwd, false)
                .alloc_chat_id(provider)
        });
        let mcp = crate::host::attach(&mut spec, &canonical_cwd, &chat.run_cwd, &chat_id, cx);
        let now = cx.now();
        let created = cx.update_global::<Self, Result<CreatedChat, String>>(|reg, _| {
            let local_id = reg
                .hub
                .spawn_session(spec)
                .map_err(|err| super::commands::failed_to_start(provider, &err))?;
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
            let mut state = AgentSessionState::new(
                local_id,
                chat_id.clone(),
                chat.run_cwd.clone(),
                provider,
                profile.as_ref(),
                initial_model,
                chat.title,
            );
            state.turn_started_at = Some(now);
            state.title_locked = true;
            state.full_auto = chat.full_auto;
            state.run_env = chat.env;
            state.set_mcp(mcp);
            let id = state.prompt_queue.enqueue(chat.prompt, Vec::new());
            state.automatic_prompt = chat.full_auto.then_some(id);
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical_cwd.clone());
            Ok(CreatedChat {
                local_id,
                chat_id: chat_id.clone(),
            })
        });
        if created.is_err() {
            cx.revoke_chat(&canonical_cwd, &chat_id);
        }
        let created = created?;
        info!(
            local_id = created.local_id,
            provider = %provider,
            run_cwd = %chat.run_cwd.display(),
            "Started unattended agent chat"
        );
        Self::ensure_working_timer_running(cx);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        Ok(created)
    }

    /// The config new `provider` chats of `project` start with (model aside).
    pub fn preferred_config(
        project: &Path,
        provider: ProviderId,
        cx: &ReadCx<'_>,
    ) -> BTreeMap<String, String> {
        cx.profiles().map_or_else(BTreeMap::new, |shared| {
            shared.preferred_config_for_workspace(&normalize_workspace_path(project), provider)
        })
    }

    /// Sends `prompt` to an existing chat for an unattended turn.
    ///
    /// Restarts the CLI with `env` and automatic approvals when needed, resuming the conversation.
    ///
    /// # Errors
    /// Returns an error when the chat is inactive, uses another provider, or has a turn in progress,
    /// or when its provider is disabled or the prompt is empty or cannot be sent.
    pub fn continue_unattended_chat(
        project: &Path,
        chat_id: &str,
        provider: ProviderId,
        prompt: &str,
        env: Vec<(String, String)>,
        cx: &mut Cx<'_>,
    ) -> Result<(), String> {
        let canonical_cwd = normalize_workspace_path(project);
        if prompt.trim().is_empty() {
            return Err(String::from(tr!(
                "agents.unattended.the_automatic_prompt_is_empty"
            )));
        }
        let session_of = |cx: &ReadCx<'_>| {
            cx.try_global::<Self>()
                .and_then(|reg| reg.workspaces.get(&canonical_cwd))
                .and_then(|rt| rt.session_by_chat_id(chat_id))
                .map(|s| {
                    (
                        s.provider,
                        s.run_state.is_busy(),
                        s.hub_connected && !s.full_auto,
                        !s.prompt_queue.is_empty()
                            || matches!(
                                s.run_state,
                                AgentRunState::Working | AgentRunState::WaitingForApproval
                            ),
                        s.last_error.clone(),
                    )
                })
        };
        let (chat_provider, _, needs_restart, in_turn, _) = session_of(cx)
            .ok_or_else(|| String::from(tr!("agents.unattended.the_chat_of_the_earlier_run")))?;
        if chat_provider != provider {
            return Err(tr!(
                "agents.unattended.the_earlier_chat_runs",
                chat_provider = chat_provider.display_name()
            ));
        }
        let enabled = cx
            .profiles()
            .is_some_and(|p| p.is_provider_enabled(provider));
        if !enabled {
            return Err(PROVIDER_DISABLED.format(&[("provider", &provider.display_name())]));
        }
        // Restarting is fine while it only connects; a running turn would be lost.
        if in_turn {
            return Err(String::from(tr!(
                "agents.unattended.the_earlier_chat_is_busy_with"
            )));
        }
        cx.update_global::<Self, _>(|reg, _| {
            let Some(s) = reg.workspaces.get_mut(&canonical_cwd).and_then(|rt| {
                rt.sessions
                    .iter_mut()
                    .find(|s| !s.ephemeral && s.chat_id == chat_id)
            }) else {
                return;
            };
            if needs_restart {
                // Its CLI asks for approvals: the next prompt reconnects it in full-auto.
                reg.hub.close_session(s.local_id);
                reg.background_follows.end_session(s.local_id);
                s.mark_parked();
            }
            s.full_auto = true;
            s.run_env = env;
        });
        Self::handle_remote_send_prompt(&canonical_cwd, chat_id, prompt, cx);
        match session_of(cx) {
            Some((_, true, ..)) => {
                info!(%chat_id, provider = %provider, "Continued unattended agent chat");
                Ok(())
            }
            Some((.., error)) => {
                Self::end_automation(&canonical_cwd, chat_id, cx);
                Err(error.unwrap_or_else(|| {
                    String::from(tr!("agents.unattended.the_prompt_could_not_be_sent"))
                }))
            }
            None => Err(String::from(tr!(
                "agents.unattended.the_chat_of_the_earlier_run"
            ))),
        }
    }

    /// `true` when `chat_id` is one of `project`'s archived chats (restorable).
    pub fn is_archived_chat(project: &Path, chat_id: &str, cx: &ReadCx<'_>) -> bool {
        let Some(profiles) = cx.profiles() else {
            return false;
        };
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&normalize_workspace_path(project)))
            .is_some_and(|rt| {
                rt.visible_archived_chats(profiles)
                    .any(|chat| chat.id == chat_id)
            })
    }

    /// Newest chat of `project` whose CLI runs in `run_cwd`, else the newest archived chat
    /// titled `title` (archived chats do not keep their folder).
    pub fn newest_chat_in(
        project: &Path,
        run_cwd: &Path,
        title: &str,
        cx: &ReadCx<'_>,
    ) -> Option<String> {
        let rt = cx
            .try_global::<Self>()?
            .workspaces
            .get(&normalize_workspace_path(project))?;
        if let Some(active) = rt
            .sessions
            .iter()
            .rev()
            .find(|s| !s.ephemeral && s.cwd == run_cwd)
        {
            return Some(active.chat_id.clone());
        }
        let profiles = cx.profiles()?;
        rt.visible_archived_chats(profiles)
            .filter(|chat| chat.title == title)
            .max_by_key(|chat| chat.updated_at_secs)
            .map(|chat| chat.id.clone())
    }

    /// Calls `callback` once when the turn of `project`'s chat `chat_id` ends (finished, failed,
    /// or CLI exited).
    ///
    /// Non-Pilot callers (e.g. PR review, PR merge fix) share the ordinary usage-limit
    /// wait-and-`continue` path and stay registered until the continued turn finishes.
    pub fn watch_turn_end(
        project: &Path,
        chat_id: String,
        callback: impl FnOnce(TurnEnd, &mut Cx<'_>) + 'static,
        cx: &mut Cx<'_>,
    ) {
        Self::register_turn_watcher(project, chat_id, false, callback, cx);
    }

    /// Calls `callback` once when a Creso Pilot chat's turn ends. Pilot manages its own
    /// usage-limit retry and provider fallback, so ordinary chat auto-continue stays out of it.
    pub fn watch_pilot_turn_end(
        project: &Path,
        chat_id: String,
        callback: impl FnOnce(TurnEnd, &mut Cx<'_>) + 'static,
        cx: &mut Cx<'_>,
    ) {
        Self::register_turn_watcher(project, chat_id, true, callback, cx);
    }

    fn register_turn_watcher(
        project: &Path,
        chat_id: String,
        handles_usage_limit: bool,
        callback: impl FnOnce(TurnEnd, &mut Cx<'_>) + 'static,
        cx: &mut Cx<'_>,
    ) {
        let canonical_cwd = normalize_workspace_path(project);
        if !cx.has_global::<TurnWatchers>() {
            cx.set_global(TurnWatchers::default());
        }
        cx.update_global::<TurnWatchers, _>(|watchers, _| {
            watchers.0.insert(
                canonical_cwd,
                chat_id,
                TurnWatcher {
                    callback: Box::new(callback),
                    handles_usage_limit,
                },
            );
        });
    }

    /// `true` when `canonical_cwd`'s chat `chat_id` is currently watched by Creso Pilot's own
    /// retry machine.
    pub(super) fn is_pilot_watched_chat(
        canonical_cwd: &Path,
        chat_id: &str,
        cx: &ReadCx<'_>,
    ) -> bool {
        cx.try_global::<TurnWatchers>()
            .and_then(|watchers| watchers.0.get(canonical_cwd, chat_id))
            .is_some_and(|watcher| watcher.handles_usage_limit)
    }

    /// Drops the pending turn callback of `project`'s chat `chat_id`.
    pub fn unwatch_turn_end(project: &Path, chat_id: &str, cx: &mut Cx<'_>) {
        let canonical_cwd = normalize_workspace_path(project);
        let watched = cx
            .try_global::<TurnWatchers>()
            .is_some_and(|watchers| watchers.0.contains(&canonical_cwd, chat_id));
        if watched {
            cx.update_global::<TurnWatchers, _>(|watchers, _| {
                watchers.0.remove(&canonical_cwd, chat_id);
            });
        }
    }

    /// Fires the chat's turn callback if one is registered and the session is no longer busy.
    pub(super) fn fire_turn_watcher(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        error: Option<String>,
        cancelled: bool,
        cx: &mut Cx<'_>,
    ) {
        if cx
            .try_global::<TurnWatchers>()
            .is_none_or(|watchers| watchers.0.is_empty())
        {
            return;
        }
        let now = cx.time();
        let Some((session, handles_usage_limit)) = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .and_then(|session| {
                cx.global::<TurnWatchers>()
                    .0
                    .get(canonical_cwd, &session.chat_id)
                    .map(|watcher| (session, watcher.handles_usage_limit))
            })
        else {
            return;
        };
        let wakeup_deadline = wakeup_only_deadline(session, now);
        let Some(end) = turn_end_of(session, error, cancelled, handles_usage_limit, now) else {
            // The agent waits for its own wake-up: check again once that wake-up stops counting,
            // so the watcher fires even if the wake-up never comes.
            if let Some(deadline) = wakeup_deadline {
                Self::recheck_turn_watcher_at(canonical_cwd.to_path_buf(), local_id, deadline, cx);
            }
            return;
        };
        let (chat_id, end) = end;
        let watcher = cx.update_global::<TurnWatchers, _>(|watchers, _| {
            watchers.0.remove(canonical_cwd, &chat_id)
        });
        if let Some(watcher) = watcher {
            if watcher.handles_usage_limit {
                Self::end_automation(canonical_cwd, &chat_id, cx);
            }
            (watcher.callback)(end, cx);
        }
    }

    /// Accepts a pending plan right away in a full-auto chat (nobody is there to review it).
    pub(super) fn accept_plan_if_unattended(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) {
        let unattended_plan = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .is_some_and(|session| session.full_auto && session.pending_plan.is_some());
        if unattended_plan {
            let _ = Self::respond_plan(canonical_cwd, local_id, true, None, cx);
        }
    }

    /// Stop or disable an automation before its normal turn callback fires.
    pub fn stop_automation(project: &Path, chat_id: &str, cx: &mut Cx<'_>) {
        Self::unwatch_turn_end(project, chat_id, cx);
        Self::end_automation(&normalize_workspace_path(project), chat_id, cx);
    }

    /// Approval and network access are process launch options. Retire the privileged CLI
    /// before the chat can accept another prompt, even if it is idle or still connecting.
    fn end_automation(cwd: &Path, chat_id: &str, cx: &mut Cx<'_>) {
        let local_id = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(cwd))
            .and_then(|rt| rt.session_by_chat_id(chat_id))
            .filter(|session| session.full_auto)
            .map(|session| session.local_id);
        let Some(local_id) = local_id else { return };
        // Its CLI closes: the subagents it waits on would answer nobody.
        creso_agents::delegation::cancel_runs_of(&mut RunHost(cx), cwd, local_id);
        creso_agents::delegation::release_chat_children(&mut RunHost(cx), cwd, chat_id);
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(session) = reg
                .workspaces
                .get_mut(cwd)
                .and_then(|rt| rt.session_mut(local_id))
            else {
                return;
            };
            if session.run_state.is_busy() {
                let _ = reg.hub.cancel_turn(local_id);
            }
            restore_manual_session(session);
            reg.close_hub_session(local_id);
            // Ignore late events, especially Connected, from the retired process.
            reg.session_index.remove(&local_id);
            reg.persist_live_session_inner(cwd, local_id, cx);
        });
        Self::notify_workspace_windows(cwd, cx);
    }
}

fn restore_manual_session(session: &mut AgentSessionState) {
    if let Some(id) = session.automatic_prompt.take() {
        session.remove_queued_prompt(id);
    }
    session.full_auto = false;
    session.run_env.clear();
    session.mark_parked();
    crate::agent_panel::mark_exited(session);
}

/// Builds the turn result; `None` while the session is still working (follow-up prompt queued,
/// plan continuation started) or its agent still has background work or a wake-up pending: the
/// agent comes back with its answer once that is done.
fn turn_end_of(
    session: &AgentSessionState,
    error: Option<String>,
    cancelled: bool,
    handles_usage_limit: bool,
    now: SystemTime,
) -> Option<(String, TurnEnd)> {
    // Non-Pilot watched chats (e.g. PR review) stay pending while waiting for a usage-limit reset.
    if !handles_usage_limit && session.usage_limit_continue.is_some() && !cancelled {
        return None;
    }
    let failed = error.is_some() || session.run_state == AgentRunState::Error;
    let waiting = session.run_state.is_busy()
        || session.model_restart.holds_queue
        || session.background.keeps_alive(now)
        || session.delegation.active > 0
        || session.delegation.wake.is_some();
    if waiting && !failed && !cancelled {
        return None;
    }
    let final_text = session
        .messages
        .iter()
        .rev()
        .find(|message| {
            message.role == ChatMessageRole::Assistant && !message.text.trim().is_empty()
        })
        .map_or_else(String::new, |message| message.text.clone());
    let error = error.or_else(|| failed.then(|| session.last_error.clone()).flatten());
    Some((
        session.chat_id.clone(),
        TurnEnd {
            ok: !failed && !cancelled,
            cancelled,
            error,
            final_text,
            limited_until: session.usage.exhausted_until(),
        },
    ))
}

/// When the agent only waits for a wake-up: the time that wake-up stops counting.
fn wakeup_only_deadline(session: &AgentSessionState, now: SystemTime) -> Option<SystemTime> {
    if session.background.is_running() {
        return None;
    }
    session
        .background
        .wakeup(now)
        .and_then(|wakeup| wakeup.at.checked_add(WAKEUP_GRACE))
}

#[cfg(test)]
mod tests;
mod watchers;
