//! Chats started by features instead of the user (Creso Pilot runs, agent PR reviews), and
//! callbacks for when their turn ends.
//!
//! An unattended chat lives in the project's runtime, so it shows in the agent panel and the
//! Remote Companion like any other chat, but its CLI runs in `run_cwd` (e.g. an issue worktree)
//! with full-auto approvals and optional extra environment variables.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use creso_agents::{
    AgentRunState, ApprovalMode, ChatMessageRole, LocalSessionId, ProviderId, SessionLaunchSpec,
    WAKEUP_GRACE,
};
use gpui_kit::{App, BorrowAppContext, Global};
use tracing::info;

use super::AgentRegistry;
use super::cli_cache::SharedCliState;
use super::commands::CreatedChat;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use crate::app_state::SharedAgentProfiles;

/// How a watched chat's turn ended.
#[derive(Debug, Clone)]
pub(crate) struct TurnEnd {
    /// The provider answered without an error.
    pub(crate) ok: bool,
    /// The user stopped the turn.
    pub(crate) cancelled: bool,
    /// Error text when the turn failed or the CLI exited.
    pub(crate) error: Option<String>,
    /// Text of the last assistant message.
    pub(crate) final_text: String,
    /// Unix time until which the account's quota is used up, when known.
    pub(crate) limited_until: Option<u64>,
}

type TurnCallback = Box<dyn FnOnce(TurnEnd, &mut App)>;

/// One-shot callbacks keyed by chat id. Only exists once a feature registered a watcher.
#[derive(Default)]
pub(crate) struct TurnWatchers {
    by_chat: HashMap<String, TurnCallback>,
}

impl Global for TurnWatchers {}

/// Parameters of an unattended chat.
pub(crate) struct UnattendedChat<'a> {
    /// Project whose agent panel shows the chat.
    pub(crate) project: &'a Path,
    /// Folder the CLI runs in.
    pub(crate) run_cwd: PathBuf,
    /// Agent CLI.
    pub(crate) provider: ProviderId,
    /// Account profile (`None` = active profile).
    pub(crate) profile_id: Option<&'a str>,
    /// Model (`None` = preferred model).
    pub(crate) model: Option<String>,
    /// Start config such as the thinking level (`None` = the workspace's preferred config, see
    /// [`AgentRegistry::preferred_config`]).
    pub(crate) initial_config: Option<BTreeMap<String, String>>,
    /// First prompt.
    pub(crate) prompt: String,
    /// Chat title.
    pub(crate) title: String,
    /// Run without permission prompts.
    pub(crate) full_auto: bool,
    /// Extra environment for the CLI.
    pub(crate) env: Vec<(String, String)>,
}

impl AgentRegistry {
    /// Starts an unattended chat and queues its first prompt.
    pub(crate) fn create_unattended_chat(
        chat: UnattendedChat<'_>,
        cx: &mut App,
    ) -> Result<CreatedChat, String> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from("Agent registry unavailable."));
        }
        let provider = chat.provider;
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        if !profiles.is_provider_enabled(provider) {
            return Err(format!(
                "{} is disabled in Settings → Agents.",
                provider.display_name()
            ));
        }
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return Err(format!("{} CLI is not installed.", provider.display_name()));
        };
        let canonical_cwd = normalize_workspace_path(chat.project);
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
        let spec = SessionLaunchSpec {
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
            unattended: chat.full_auto,
            extra_env: chat.env.clone(),
            restore_cwd: None,
        };
        let created = cx.update_global::<Self, Result<CreatedChat, String>>(|reg, _| {
            let local_id = reg
                .hub
                .spawn_session(spec)
                .map_err(|err| format!("Failed to start {}: {err}", provider.display_name()))?;
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
            let chat_id = runtime.alloc_chat_id(provider);
            let mut state = AgentSessionState::new(
                local_id,
                chat_id.clone(),
                chat.run_cwd.clone(),
                provider,
                profile.as_ref(),
                initial_model,
                chat.title,
            );
            state.title_locked = true;
            state.full_auto = chat.full_auto;
            state.run_env = chat.env;
            state.prompt_queue.enqueue(chat.prompt, Vec::new());
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical_cwd.clone());
            Ok(CreatedChat { local_id, chat_id })
        })?;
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
    pub(crate) fn preferred_config(
        project: &Path,
        provider: ProviderId,
        cx: &App,
    ) -> BTreeMap<String, String> {
        cx.try_global::<SharedAgentProfiles>()
            .map_or_else(BTreeMap::new, |shared| {
                shared
                    .config
                    .preferred_config_for_workspace(&normalize_workspace_path(project), provider)
            })
    }

    /// Sends `prompt` to an existing `provider` chat of `project` and runs it unattended from
    /// now on (full-auto, `env`). A chat whose CLI runs with approvals is restarted for that
    /// (the CLI resumes the conversation). Fails when the chat is not active (gone or archived),
    /// runs another provider, its provider is disabled, it is busy with approvals, or the prompt
    /// could not be sent.
    pub(crate) fn continue_unattended_chat(
        project: &Path,
        chat_id: &str,
        provider: ProviderId,
        prompt: &str,
        env: Vec<(String, String)>,
        cx: &mut App,
    ) -> Result<(), String> {
        let canonical_cwd = normalize_workspace_path(project);
        let session_of = |cx: &App| {
            cx.try_global::<Self>()
                .and_then(|reg| reg.workspaces.get(&canonical_cwd))
                .and_then(|rt| rt.session_by_chat_id(chat_id))
                .map(|s| {
                    (
                        s.provider,
                        s.run_state.is_busy(),
                        s.hub_connected && !s.full_auto,
                        matches!(
                            s.run_state,
                            AgentRunState::Working | AgentRunState::WaitingForApproval
                        ),
                        s.last_error.clone(),
                    )
                })
        };
        let (chat_provider, _, needs_restart, in_turn, _) = session_of(cx)
            .ok_or_else(|| String::from("The chat of the earlier run is not active."))?;
        if chat_provider != provider {
            return Err(format!(
                "The earlier chat runs {}.",
                chat_provider.display_name()
            ));
        }
        let enabled = cx
            .try_global::<SharedAgentProfiles>()
            .is_some_and(|p| p.config.is_provider_enabled(provider));
        if !enabled {
            return Err(format!(
                "{} is disabled in Settings → Agents.",
                provider.display_name()
            ));
        }
        // Restarting is fine while it only connects; a running turn would be lost.
        if in_turn && needs_restart {
            return Err(String::from("The earlier chat is busy with approvals."));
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
                Err(error.unwrap_or_else(|| String::from("The prompt could not be sent.")))
            }
            None => Err(String::from("The chat of the earlier run is not active.")),
        }
    }

    /// `true` when `chat_id` is one of `project`'s archived chats (restorable).
    pub(crate) fn is_archived_chat(project: &Path, chat_id: &str, cx: &App) -> bool {
        let Some(profiles) = cx.try_global::<SharedAgentProfiles>() else {
            return false;
        };
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&normalize_workspace_path(project)))
            .is_some_and(|rt| {
                rt.visible_archived_chats(&profiles.config)
                    .any(|chat| chat.id == chat_id)
            })
    }

    /// Newest chat of `project` whose CLI runs in `run_cwd`, else the newest archived chat
    /// titled `title` (archived chats do not keep their folder).
    pub(crate) fn newest_chat_in(
        project: &Path,
        run_cwd: &Path,
        title: &str,
        cx: &App,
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
        let profiles = &cx.try_global::<SharedAgentProfiles>()?.config;
        rt.visible_archived_chats(profiles)
            .filter(|chat| chat.title == title)
            .max_by_key(|chat| chat.updated_at_secs)
            .map(|chat| chat.id.clone())
    }

    /// Calls `callback` once when the chat's turn ends (finished, failed, or CLI exited).
    pub(crate) fn watch_turn_end(
        chat_id: String,
        callback: impl FnOnce(TurnEnd, &mut App) + 'static,
        cx: &mut App,
    ) {
        if !cx.has_global::<TurnWatchers>() {
            cx.set_global(TurnWatchers::default());
        }
        cx.update_global::<TurnWatchers, _>(|watchers, _| {
            watchers.by_chat.insert(chat_id, Box::new(callback));
        });
    }

    /// Drops a pending turn callback.
    pub(crate) fn unwatch_turn_end(chat_id: &str, cx: &mut App) {
        let watched = cx
            .try_global::<TurnWatchers>()
            .is_some_and(|watchers| watchers.by_chat.contains_key(chat_id));
        if watched {
            cx.update_global::<TurnWatchers, _>(|watchers, _| {
                watchers.by_chat.remove(chat_id);
            });
        }
    }

    /// Fires the chat's turn callback if one is registered and the session is no longer busy.
    pub(super) fn fire_turn_watcher(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        error: Option<String>,
        cancelled: bool,
        cx: &mut App,
    ) {
        if cx
            .try_global::<TurnWatchers>()
            .is_none_or(|watchers| watchers.by_chat.is_empty())
        {
            return;
        }
        let now = SystemTime::now();
        let Some(session) = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .filter(|session| {
                cx.global::<TurnWatchers>()
                    .by_chat
                    .contains_key(&session.chat_id)
            })
        else {
            return;
        };
        let wakeup_deadline = wakeup_only_deadline(session, now);
        let Some(end) = turn_end_of(session, error, cancelled, now) else {
            // The agent waits for its own wake-up: check again once that wake-up stops counting,
            // so the watcher fires even if the wake-up never comes.
            if let Some(deadline) = wakeup_deadline {
                Self::recheck_turn_watcher_at(canonical_cwd.to_path_buf(), local_id, deadline, cx);
            }
            return;
        };
        let (chat_id, end) = end;
        let callback =
            cx.update_global::<TurnWatchers, _>(|watchers, _| watchers.by_chat.remove(&chat_id));
        if let Some(callback) = callback {
            callback(end, cx);
        }
    }

    /// Accepts a pending plan right away in a full-auto chat (nobody is there to review it).
    pub(super) fn accept_plan_if_unattended(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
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

    /// Cancels the running turn of the chat `chat_id` in `project`, if any.
    pub(crate) fn cancel_chat_turn(project: &Path, chat_id: &str, cx: &mut App) {
        let canonical_cwd = normalize_workspace_path(project);
        let local_id = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&canonical_cwd))
            .and_then(|rt| rt.session_by_chat_id(chat_id))
            .filter(|session| session.run_state.is_busy())
            .map(|session| session.local_id);
        if let Some(local_id) = local_id {
            let _ = Self::cancel_turn(&canonical_cwd, local_id, cx);
        }
    }
}

/// Builds the turn result; `None` while the session is still working (follow-up prompt queued,
/// plan continuation started) or its agent still has background work or a wake-up pending: the
/// agent comes back with its answer once that is done.
fn turn_end_of(
    session: &AgentSessionState,
    error: Option<String>,
    cancelled: bool,
    now: SystemTime,
) -> Option<(String, TurnEnd)> {
    let failed = error.is_some() || session.run_state == AgentRunState::Error;
    let waiting = session.run_state.is_busy() || session.background.keeps_alive(now);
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
    if !session.background.tasks().is_empty() {
        return None;
    }
    session
        .background
        .wakeup(now)
        .and_then(|wakeup| wakeup.at.checked_add(WAKEUP_GRACE))
}

#[cfg(test)]
mod tests;
