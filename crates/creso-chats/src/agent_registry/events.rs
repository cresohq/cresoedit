//! Central `AgentHub` event reduction, prompt queue draining, auto-parking, and ephemeral commit
//! session routing for [`AgentRegistry`].

use crate::agent_panel::AgentSessionState;
use crate::words::ChatError;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::context::{Cx, ReadCx};
use crate::phone::Phone;
use creso_agents::delegation::{self as runs, DelegationHost as _};
use creso_agents::{
    AgentEvent, AgentRunState, ChatMessageRole, LocalSessionId, QueuedPrompt, SteerOutcome,
};

use super::AgentRegistry;
use super::delegation::RunHost;
use super::ephemeral::EphemeralFailure;
use super::queue_policy::{QueueAction, queue_action};
use super::turn_activity::{after_event, edit_claim};
use crate::agent_panel::state::handoff_files::HandoffFiles;
use crate::agent_panel::{Effect, TurnOutcome, event_session_id, reduce_agent_event};

/// Short grace window after `TurnCompleted` before auto-parking an idle CLI subprocess.
///
/// Gives background title generation (e.g. Codex `thread/name/set`) and immediate follow-up
/// prompts a brief moment to complete while ensuring zero idle CLI processes remain in RAM.
pub(super) const AUTO_PARK_AFTER_TURN_DELAY: Duration = Duration::from_secs(6);

impl AgentRegistry {
    /// Applies a drained batch of hub events. The clients hear once what all of them changed.
    pub(super) fn apply_agent_event_batch(events: Vec<AgentEvent>, cx: &mut Cx<'_>) {
        if events.is_empty() || !cx.has_global::<Self>() {
            return;
        }
        let profiles = cx.profiles().cloned().unwrap_or_default();
        let prompt_suggestions = cx
            .settings()
            .is_some_and(|settings| settings.prompt_suggestions);
        let clock = cx.clock();

        for event in events {
            if matches!(
                event,
                AgentEvent::PromptSuggestionsUpdated {
                    suggestion: Some(_),
                    ..
                }
            ) && !prompt_suggestions
            {
                continue;
            }
            // Before the session lookup: a deleted chat's tasks still end their follow tabs.
            Self::end_background_follows(&event, cx);
            let local_id = event_session_id(&event);
            let Some(canonical_cwd) = cx.global::<Self>().session_index.get(&local_id).cloned()
            else {
                continue;
            };
            if runs::close_stray_child(&mut RunHost(cx), &canonical_cwd, local_id, &event) {
                continue;
            }
            let event = if cx
                .global::<Self>()
                .archive_connections
                .contains_key(&local_id)
            {
                match Self::handle_archive_event(
                    &canonical_cwd,
                    local_id,
                    event,
                    &profiles,
                    clock,
                    cx,
                ) {
                    Some(event) => event,
                    None => continue,
                }
            } else {
                event
            };
            let claim = edit_claim(&event);
            let commands_reported = matches!(event, AgentEvent::CommandsUpdated { .. });
            let quota_updated = matches!(
                event,
                AgentEvent::UsageUpdated { .. } | AgentEvent::AccountUpdated { .. }
            );
            if matches!(event, AgentEvent::PermissionRequested { .. }) {
                Self::allow_child_as_parent(&canonical_cwd, local_id, cx);
            }
            let child_change = runs::child_change(RunHost(cx).book(), &event);
            let (effect, history, confirmed) = cx.update_global::<Self, _>(|reg, _| {
                let mut session = reg
                    .workspaces
                    .get_mut(&canonical_cwd)
                    .and_then(|rt| rt.session_mut(local_id));
                let mode = session.as_ref().map_or_else(
                    || profiles.approval_mode_for_workspace(&canonical_cwd),
                    |s| s.approval_mode(&canonical_cwd, &profiles),
                );
                let was_busy = session.as_ref().is_some_and(|s| s.run_state.is_busy());
                let effect = reduce_agent_event(
                    session.as_deref_mut(),
                    event,
                    mode,
                    Some(canonical_cwd.as_path()),
                    clock,
                );
                let history = after_event(session.as_deref(), was_busy, claim, clock);
                if commands_reported && let Some(runtime) = reg.workspaces.get_mut(&canonical_cwd) {
                    runtime.remember_commands(local_id);
                }
                if quota_updated {
                    super::quota::sync_sibling_quota(&mut reg.workspaces, &canonical_cwd, local_id);
                }
                let confirmed = reg
                    .workspaces
                    .get_mut(&canonical_cwd)
                    .and_then(|rt| rt.session_mut(local_id))
                    .is_some_and(AgentSessionState::confirm_sent);
                (effect, history, confirmed)
            });
            if let Some(history) = history {
                cx.record_turn_activity(history, &canonical_cwd);
            }

            Self::apply_agent_effect(&canonical_cwd, local_id, effect, cx);
            if confirmed {
                // Unless the effect saved the chat with it.
                Self::save_settled(&canonical_cwd, local_id, cx);
            }
            if let Some(change) = child_change {
                runs::mirror_child_change(&mut RunHost(cx), &canonical_cwd, local_id, &change);
            }
        }
    }

    fn apply_agent_effect(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        effect: Effect,
        cx: &mut Cx<'_>,
    ) {
        match effect {
            Effect::None => {
                // Streaming deltas and tool updates otherwise never hit disk until the turn ends.
                let should_checkpoint = cx
                    .global::<Self>()
                    .workspaces
                    .get(canonical_cwd)
                    .and_then(|rt| rt.session(local_id))
                    .is_some_and(|session| {
                        session.run_state.is_busy() && !session.messages.is_empty()
                    });
                if should_checkpoint {
                    cx.update_global::<Self, _>(|reg, cx| {
                        reg.persist_live_session_throttled(canonical_cwd, local_id, cx);
                    });
                }
            }
            Effect::Connected => {
                Self::set_on_connect(canonical_cwd, local_id, cx);
                cx.update_global::<Self, _>(|reg, cx| {
                    reg.persist_live_session_inner(canonical_cwd, local_id, cx);
                });
                Self::dispatch_next_queued_prompt(canonical_cwd, local_id, cx);
            }
            Effect::TitleChanged => Self::handle_title_changed(canonical_cwd, local_id, cx),
            Effect::WaitForApproval => {
                cx.update_global::<Self, _>(|reg, cx| {
                    reg.persist_live_session_inner(canonical_cwd, local_id, cx);
                });
                Self::accept_plan_if_unattended(canonical_cwd, local_id, cx);
            }
            Effect::Approve {
                request_id,
                option_id,
            } => {
                let _ = cx
                    .global::<Self>()
                    .hub
                    .respond_permission(local_id, request_id, option_id);
                Self::note_allowed_child(canonical_cwd, local_id, cx);
            }
            Effect::AccountUpdated => Self::sync_account_hint(canonical_cwd, local_id, cx),
            Effect::TurnStarted => {
                Self::clear_usage_limit_continue(canonical_cwd, local_id, cx);
                Self::handle_autonomous_turn_started(canonical_cwd, local_id, cx);
            }
            Effect::StopCancelledWakeup => {
                Self::clear_usage_limit_continue(canonical_cwd, local_id, cx);
                Self::handle_autonomous_turn_started(canonical_cwd, local_id, cx);
                Self::stop_cancelled_wakeup_turn(local_id, cx);
            }
            Effect::BackgroundChanged => {
                Self::handle_background_changed(canonical_cwd, local_id, cx);
            }
            Effect::TurnCompleted {
                stop_reason,
                outcome,
            } => Self::handle_turn_completed(
                canonical_cwd,
                local_id,
                stop_reason.as_deref(),
                outcome,
                cx,
            ),
            Effect::Error(error) => {
                Self::handle_session_error(canonical_cwd, local_id, error, cx);
            }
            Effect::SteerFinished { requeued } => {
                Self::handle_steer_finished(canonical_cwd, local_id, requeued, cx);
            }
            Effect::Exited => {
                cx.update_global::<Self, _>(|reg, cx| {
                    reg.persist_live_session_inner(canonical_cwd, local_id, cx);
                });
                Self::fire_turn_watcher(
                    canonical_cwd,
                    local_id,
                    Some(ChatError::CliExited),
                    false,
                    cx,
                );
                runs::cancel_runs_of(&mut RunHost(cx), canonical_cwd, local_id);
                Self::deliver_ephemeral_error(
                    canonical_cwd,
                    local_id,
                    EphemeralFailure::Exited,
                    cx,
                );
                Self::evict_if_unused(canonical_cwd, cx);
            }
        }
    }

    fn handle_title_changed(canonical_cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        let now = cx.time();
        let should_park_now = cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_inner(canonical_cwd, local_id, cx);
            reg.workspaces
                .get(canonical_cwd)
                .and_then(|rt| rt.session(local_id))
                .is_some_and(|s| !s.messages.is_empty() && s.can_auto_park_after_turn(now))
        });
        if should_park_now {
            Self::park_session_if_auto_parkable(local_id, cx);
        }
    }

    pub(super) fn handle_session_error(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        error: ChatError,
        cx: &mut Cx<'_>,
    ) {
        let message = error.to_string();
        runs::note_usage_limit(&mut RunHost(cx), canonical_cwd, local_id, Some(&message));
        // A failed turn waits on no subagent; a failed subagent ends its run below.
        if !runs::is_child(&RunHost(cx), canonical_cwd, local_id) {
            runs::cancel_runs_of(&mut RunHost(cx), canonical_cwd, local_id);
            Self::maybe_arm_usage_limit_continue_on_error(canonical_cwd, local_id, &message, cx);
        }
        Self::fire_turn_watcher(canonical_cwd, local_id, Some(error.clone()), false, cx);
        Self::deliver_ephemeral_error(canonical_cwd, local_id, EphemeralFailure::Error(error), cx);
        Self::evict_if_unused(canonical_cwd, cx);
    }

    fn handle_steer_finished(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        requeued: bool,
        cx: &mut Cx<'_>,
    ) {
        cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_inner(canonical_cwd, local_id, cx);
        });
        // The turn ended before the steer arrived: send it as the next prompt.
        if requeued {
            Self::dispatch_next_queued_prompt(canonical_cwd, local_id, cx);
        }
    }

    fn sync_account_hint(canonical_cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        let hint_update = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .and_then(|s| {
                s.profile_id
                    .clone()
                    .map(|pid| (s, pid, s.account_label.clone()))
            });
        if let Some((session, profile_id, account_label)) = hint_update
            && let Some(shared) = cx.profiles()
            // A chat on its own "Use API key" choice signs in differently from its profile.
            && !shared
                .profile_by_id(&profile_id)
                .is_some_and(|profile| session.overrides_api_key(profile))
        {
            let provider = session.provider;
            let codex_usage =
                (provider == creso_agents::ProviderId::Codex).then(|| session.usage.clone());
            let mut updated = shared.clone();
            updated.update_account_hint(provider, Some(&profile_id), account_label);
            cx.save_profiles(updated);
            if let Some(usage) = codex_usage {
                crate::account_usage::AccountUsageStore::record_codex(&profile_id, usage, cx);
            }
        }
    }

    fn handle_turn_completed(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        stop_reason: Option<&str>,
        outcome: TurnOutcome,
        cx: &mut Cx<'_>,
    ) {
        let cancelled = crate::agent_panel::is_cancel_reason(stop_reason);
        if !cancelled {
            runs::note_usage_limit(&mut RunHost(cx), canonical_cwd, local_id, None);
        }
        if runs::finish_child_turn(&mut RunHost(cx), canonical_cwd, local_id, cancelled) {
            return;
        }
        if cancelled {
            runs::cancel_runs_of(&mut RunHost(cx), canonical_cwd, local_id);
        } else if outcome != TurnOutcome::WaitingForPlan {
            runs::end_foreground_runs(&mut RunHost(cx), canonical_cwd, local_id);
        }
        Self::finish_ephemeral_if_needed(canonical_cwd, local_id, outcome, cx);
        cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_inner(canonical_cwd, local_id, cx);
        });
        let waiting_usage_limit = if outcome == TurnOutcome::Finished && !cancelled {
            Self::maybe_arm_usage_limit_continue_on_completed(canonical_cwd, local_id, cx)
                || Self::has_usage_limit_continue(canonical_cwd, local_id, cx)
        } else {
            Self::has_usage_limit_continue(canonical_cwd, local_id, cx)
        };
        if !waiting_usage_limit
            && !Self::dispatch_plan_continue_if_needed(canonical_cwd, local_id, cx)
        {
            Self::continue_prompt_queue(canonical_cwd, local_id, stop_reason, cx);
        }
        if outcome == TurnOutcome::Finished {
            Self::fire_turn_watcher(canonical_cwd, local_id, None, cancelled, cx);
        }
        // A phone asked for the state of a project that only a terminal shows.
        let runtime = cx.global::<Self>().workspaces.get(canonical_cwd);
        let is_headless = runtime.is_some_and(|rt| {
            !rt.is_window_open()
                || (rt.git_cache.is_some() && Self::no_editor_shows(canonical_cwd, cx))
        });
        if is_headless {
            Self::refresh_headless_git_async(canonical_cwd.to_path_buf(), cx);
        }
        Self::schedule_auto_park(local_id, canonical_cwd.to_path_buf(), cx);
    }

    fn schedule_auto_park(local_id: LocalSessionId, canonical_cwd: PathBuf, cx: &ReadCx<'_>) {
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(AUTO_PARK_AFTER_TURN_DELAY)
                .await;
            cx.update(|cx| {
                Self::park_session_if_auto_parkable(local_id, cx);
                Self::evict_if_unused(&canonical_cwd, cx);
            });
        })
        .detach();
    }

    fn finish_ephemeral_if_needed(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        outcome: TurnOutcome,
        cx: &mut Cx<'_>,
    ) {
        if outcome == TurnOutcome::WaitingForPlan {
            return;
        }
        let info = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .filter(|s| s.ephemeral || outcome == TurnOutcome::CloseEphemeral)
            .map(|s| {
                let text = s
                    .messages
                    .iter()
                    .rfind(|m| m.role == ChatMessageRole::Assistant)
                    .map(|m| m.text.clone())
                    .filter(|text| !text.trim().is_empty());
                match (text, s.last_error.clone()) {
                    (None, Some(error)) => Err(EphemeralFailure::Error(error)),
                    (text, _) => Ok(text),
                }
            });

        let Some(result) = info else {
            return;
        };

        Self::discard_ephemeral_session(local_id, cx);

        crate::clients::once_ended(local_id, result, cx);
    }

    fn deliver_ephemeral_error(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        failure: EphemeralFailure,
        cx: &mut Cx<'_>,
    ) {
        if runs::fail_child(
            &mut RunHost(cx),
            canonical_cwd,
            local_id,
            &failure.agent_text(),
        ) {
            return;
        }
        let session = cx.global::<Self>().workspaces.get(canonical_cwd);
        let session = session.and_then(|rt| rt.session(local_id));
        if session.is_some_and(|session| session.ephemeral) {
            Self::discard_ephemeral_session(local_id, cx);
            crate::clients::once_ended(local_id, Err(failure), cx);
        }
    }

    pub fn continue_prompt_queue(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        stop_reason: Option<&str>,
        cx: &mut Cx<'_>,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        let action = cx.update_global::<Self, _>(|reg, _| {
            let rt = reg.workspaces.get_mut(canonical_cwd)?;
            let s = rt.session_mut(local_id)?;
            match queue_action(s.run_state, s.send_now.is_some(), stop_reason) {
                QueueAction::ClearSendNow => {
                    s.send_now = None;
                    Some(false)
                }
                QueueAction::Dispatch => Some(true),
                QueueAction::Pause => Some(false),
            }
        });
        if action == Some(true) {
            Self::dispatch_next_queued_prompt(canonical_cwd, local_id, cx);
        }
    }

    /// Selects one queued prompt and interrupts the current turn if needed.
    ///
    /// # Errors
    /// Returns an error if a required plan rejection or turn cancellation cannot be sent.
    pub fn send_queued_prompt_now(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt_id: u64,
        allow_plan_rejection: bool,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        let local_id = Self::ensure_session_connected(cwd, local_id, cx);
        let Some(has_plan) = Self::with_session_mut(cwd, local_id, cx, |session| {
            let has_plan = session.pending_plan.is_some();
            if !session.hub_connected
                || session.rewinding
                || session.send_now.is_some()
                || (has_plan && !allow_plan_rejection)
                || !session.prompt_queue.iter().any(|item| item.id == prompt_id)
            {
                return None;
            }
            // Rejecting a finished plan can dispatch the queue immediately.
            session.send_now = Some(prompt_id);
            Some(has_plan)
        })
        .flatten() else {
            return Ok(());
        };

        let plan_result = if has_plan {
            Self::answer_open_plan(cwd, local_id, false, cx)
        } else {
            Ok(())
        };
        let result = plan_result.and_then(|()| {
            let Some(run_state) = Self::with_session_mut(cwd, local_id, cx, |session| {
                (session.send_now == Some(prompt_id)).then_some(session.run_state)
            })
            .flatten() else {
                return Ok(());
            };
            match run_state {
                AgentRunState::Working | AgentRunState::WaitingForApproval => {
                    Self::interrupt_turn(cwd, local_id, cx)?;
                }
                AgentRunState::Connecting | AgentRunState::Idle | AgentRunState::Error => {}
            }
            Self::dispatch_next_queued_prompt(cwd, local_id, cx);
            Ok(())
        });
        if result.is_err() {
            Self::with_session_mut(cwd, local_id, cx, |session| {
                if session.send_now == Some(prompt_id) {
                    session.send_now = None;
                }
            });
        }
        result
    }

    /// Sends one queued prompt into the running turn once the chat is saved with it on its way.
    /// The answer arrives as [`AgentEvent::SteerFinished`].
    pub fn steer_queued_prompt(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt_id: u64,
        cx: &mut Cx<'_>,
    ) {
        let Some(prompt) = Self::with_session_mut(cwd, local_id, cx, |s| {
            if let Some(folder) = s.target_folder() {
                folder.ok()?;
            }
            let mut prompt = s.take_for_steer(prompt_id)?;
            if let Some(t) = &s.target {
                t.map_attachments(cwd, &mut prompt.attachments);
            }
            Some(prompt)
        })
        .flatten() else {
            return;
        };
        cx.update_global::<Self, _>(|reg, cx| reg.persist_live_session_inner(cwd, local_id, cx));
        let saved = Self::chats_saved(cwd, cx);
        let cwd = cwd.to_path_buf();
        cx.spawn(async move |cx| {
            let saved = saved.await.map_err(ChatError::NotSaved);
            cx.update(|cx| Self::steer_saved(&cwd, local_id, prompt, saved, cx));
        })
        .detach();
    }

    /// Hands a steered prompt to the agent, unless it went back to the queue meanwhile.
    fn steer_saved(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: QueuedPrompt,
        saved: Result<(), ChatError>,
        cx: &mut Cx<'_>,
    ) {
        let id = prompt.id;
        let spoken = Phone::call_note(cwd, local_id, cx);
        let text = Self::with_session_mut(cwd, local_id, cx, |s| {
            let waits = s.pending_steers.iter().any(|other| other.id == id);
            waits.then(|| {
                let text = spoken
                    .and_then(|note| {
                        creso_agents::creso_mcp::delegation::prompt_with_context(
                            &prompt.text,
                            &note,
                        )
                    })
                    .unwrap_or(prompt.text);
                s.setup.wire_steer(id, text)
            })
        });
        let Some(text) = text.flatten() else {
            return;
        };
        let sent = saved.and_then(|()| {
            let hub = &cx.global::<Self>().hub;
            let sent = hub.steer_prompt(local_id, id, text, prompt.attachments);
            sent.map_err(ChatError::from)
        });
        if let Err(error) = sent {
            tracing::warn!(%error, "A message did not go into the running turn");
            let requeued = Self::with_session_mut(cwd, local_id, cx, |s| {
                s.last_error = Some(error);
                s.finish_steer(id, SteerOutcome::Requeue)
            });
            Self::handle_steer_finished(cwd, local_id, requeued == Some(true), cx);
        }
    }

    pub fn dispatch_next_queued_prompt(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        if Self::holds_for_change(canonical_cwd, local_id, cx) {
            return;
        }
        let next_item = cx.update_global::<Self, _>(|reg, _| {
            let rt = reg.workspaces.get_mut(canonical_cwd)?;
            let s = rt.session_mut(local_id)?;
            if s.run_state.is_busy()
                || !s.hub_connected
                || s.rewinding
                || s.handoff_files == HandoffFiles::Collecting
                // One message the user picked goes out nevertheless.
                || (s.queue_paused && s.send_now.is_none())
            {
                return None;
            }
            let Some(item) = s.next_queued_prompt().cloned() else {
                s.send_now = None;
                return None;
            };
            Some((s.chat_id.clone(), item))
        });

        let Some((chat_id, item)) = next_item else {
            runs::dispatch_wake(&mut RunHost(cx), canonical_cwd, local_id);
            return;
        };

        if Self::pause_if_window_editing_queue_item(canonical_cwd, &chat_id, item.id, cx) {
            return;
        }

        if Self::restart_before_queue(canonical_cwd, local_id, cx)
            || Self::start_handoff_files(canonical_cwd, local_id, &item.attachments, cx)
        {
            return;
        }
        // The chat is saved with the message on its way, which must not be queued as well then, or
        // a restart would send it twice.
        let place = Self::with_session_mut(canonical_cwd, local_id, cx, |s| {
            s.send_now = None;
            let place = s.prompt_queue.iter().position(|other| other.id == item.id);
            s.prompt_queue.remove(item.id);
            let unasked = s.unasked_prompts.contains(&item.id);
            s.next_is_queued(item.id);
            place.map(|place| (place, unasked))
        });
        if !Self::dispatch_prompt_now(canonical_cwd, local_id, &item.text, &item.attachments, cx) {
            let (place, unasked) = place.flatten().unwrap_or_default();
            Self::with_session_mut(canonical_cwd, local_id, cx, |s| {
                s.mark_unasked(item.id, unasked);
                s.prompt_queue.put_back(item, place);
            });
        }
    }

    fn pause_if_window_editing_queue_item(
        canonical_cwd: &Path,
        chat_id: &str,
        item_id: u64,
        cx: &mut Cx<'_>,
    ) -> bool {
        Self::window_editing_queue_item(canonical_cwd, chat_id, item_id, true, cx)
    }

    /// Whether a desktop window is editing queue item `item_id` of `chat_id`. With
    /// `resume_queue`, the edit resumes the queue once it is saved or discarded.
    pub(super) fn window_editing_queue_item(
        canonical_cwd: &Path,
        chat_id: &str,
        item_id: u64,
        resume_queue: bool,
        cx: &mut Cx<'_>,
    ) -> bool {
        crate::clients::holds_queued(canonical_cwd, chat_id, item_id, resume_queue, cx)
    }
}
