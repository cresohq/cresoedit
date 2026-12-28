//! Central `AgentHub` event reduction, prompt queue draining, auto-parking, and ephemeral commit
//! session routing for [`AgentRegistry`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use creso_agents::delegation::{self as runs, DelegationHost as _};
use creso_agents::{
    AgentError, AgentEvent, AgentRunState, ApprovalMode, ChatMessageRole, LocalSessionId,
    SteerOutcome,
};
use creso_kit::{App, BorrowAppContext};

use super::AgentRegistry;
use super::delegation::RunHost;
use super::desktop::DesktopUpdateBatch;
use super::ephemeral::{EphemeralFailure, EphemeralResult};
use super::queue_policy::{QueueAction, queue_action};
use super::turn_activity::{TurnActivity, edit_claim};
use crate::agent_panel::state::handoff_files::HandoffFiles;
use crate::agent_panel::{Effect, TurnOutcome, event_session_id, reduce_agent_event};
use crate::host::{AgentHost, QueueEdit};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// Short grace window after `TurnCompleted` before auto-parking an idle CLI subprocess.
///
/// Gives background title generation (e.g. Codex `thread/name/set`) and immediate follow-up
/// prompts a brief moment to complete while ensuring zero idle CLI processes remain in RAM.
pub(super) const AUTO_PARK_AFTER_TURN_DELAY: Duration = Duration::from_secs(6);

const fn affects_edited_files(event: &AgentEvent) -> bool {
    matches!(
        event,
        AgentEvent::ToolCallUpdated { .. } | AgentEvent::CodexCheckpointRecorded { .. }
    )
}

fn queue_desktop_update(
    pending: &mut BTreeMap<PathBuf, DesktopUpdateBatch>,
    cwd: PathBuf,
    update: DesktopUpdateBatch,
) {
    pending
        .entry(cwd)
        .and_modify(|existing| *existing = existing.merge(update))
        .or_insert(update);
}

impl AgentRegistry {
    /// Applies a drained batch of hub events on the UI thread, coalescing desktop window
    /// notifications per workspace so streaming bursts never flood `cx.defer` or starve frames.
    pub(super) fn apply_agent_event_batch(events: Vec<AgentEvent>, cx: &mut App) {
        if events.is_empty() || !cx.has_global::<Self>() {
            return;
        }
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|g| g.config.clone());
        let now = Instant::now();
        let mut pending_notifications: BTreeMap<PathBuf, DesktopUpdateBatch> = BTreeMap::new();

        for event in events {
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
                let mode = profiles.approval_mode_for_workspace(&canonical_cwd);
                match Self::handle_archive_event(&canonical_cwd, local_id, event, mode, now, cx) {
                    Some(event) => event,
                    None => continue,
                }
            } else {
                event
            };
            let edited_files_changed = affects_edited_files(&event);
            let claim = edit_claim(&event);
            let commands_reported = matches!(event, AgentEvent::CommandsUpdated { .. });
            let quota_updated = matches!(
                event,
                AgentEvent::UsageUpdated { .. } | AgentEvent::AccountUpdated { .. }
            );
            let child_change = runs::child_change(RunHost(cx).book(), &event);
            let (effect, history, synced_cwds) = cx.update_global::<Self, _>(|reg, _| {
                let mut session = reg
                    .workspaces
                    .get_mut(&canonical_cwd)
                    .and_then(|rt| rt.session_mut(local_id));
                let mode = if session.as_ref().is_some_and(|s| s.full_auto) {
                    ApprovalMode::AutoApprove
                } else {
                    profiles.approval_mode_for_workspace(&canonical_cwd)
                };
                let was_busy = session.as_ref().is_some_and(|s| s.run_state.is_busy());
                let effect = reduce_agent_event(
                    session.as_deref_mut(),
                    event,
                    mode,
                    Some(canonical_cwd.as_path()),
                    now,
                );
                let history = TurnActivity::after_event(session.as_deref(), was_busy, claim);
                if commands_reported && let Some(runtime) = reg.workspaces.get_mut(&canonical_cwd) {
                    runtime.remember_commands(local_id);
                }
                let synced_cwds = if quota_updated {
                    super::quota::sync_sibling_quota(&mut reg.workspaces, &canonical_cwd, local_id)
                } else {
                    Vec::new()
                };
                (effect, history, synced_cwds)
            });
            if let Some(history) = history
                && let Some(host) = AgentHost::get(cx)
            {
                (host.record_turn_activity)(history, &canonical_cwd, cx);
            }

            let update = match &effect {
                Effect::TurnCompleted { .. } => DesktopUpdateBatch::turn_ended(),
                Effect::None if edited_files_changed => DesktopUpdateBatch::edited_files(),
                Effect::None
                | Effect::TurnStarted
                | Effect::StopCancelledWakeup
                | Effect::BackgroundChanged => DesktopUpdateBatch::stream(),
                _ => DesktopUpdateBatch::session(),
            };
            Self::apply_agent_effect(&canonical_cwd, local_id, effect, cx);
            if let Some(change) = child_change {
                runs::mirror_child_change(&mut RunHost(cx), &canonical_cwd, local_id, &change);
            }
            queue_desktop_update(&mut pending_notifications, canonical_cwd, update);
            for synced_cwd in synced_cwds {
                queue_desktop_update(
                    &mut pending_notifications,
                    synced_cwd,
                    DesktopUpdateBatch::stream(),
                );
            }
        }

        for (canonical_cwd, update) in pending_notifications {
            Self::notify_desktop_agents_batch(&canonical_cwd, update, cx);
        }
    }

    fn apply_agent_effect(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        effect: Effect,
        cx: &mut App,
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
                cx.update_global::<Self, _>(|reg, cx| {
                    reg.persist_live_session_inner(canonical_cwd, local_id, cx);
                });
                Self::dispatch_next_queued_prompt(canonical_cwd, local_id, cx);
            }
            Effect::TitleChanged => {
                let should_park_now = cx.update_global::<Self, _>(|reg, cx| {
                    reg.persist_live_session_inner(canonical_cwd, local_id, cx);
                    reg.workspaces
                        .get(canonical_cwd)
                        .and_then(|rt| rt.session(local_id))
                        .is_some_and(|s| !s.messages.is_empty() && s.can_auto_park_after_turn())
                });
                if should_park_now {
                    Self::park_session_if_auto_parkable(local_id, cx);
                }
            }
            Effect::WaitForApproval => {
                cx.update_global::<Self, _>(|reg, cx| {
                    reg.persist_live_session_inner(canonical_cwd, local_id, cx);
                });
                Self::ensure_working_timer_running(cx);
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
            Effect::Error(message) => {
                Self::handle_session_error(canonical_cwd, local_id, message, cx);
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
                    Some(String::from(tr!("agents.events.the_agent_cli_exited"))),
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

    fn handle_session_error(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        message: String,
        cx: &mut App,
    ) {
        runs::note_usage_limit(&mut RunHost(cx), canonical_cwd, local_id, Some(&message));
        // A failed turn waits on no subagent; a failed subagent ends its run below.
        if !runs::is_child(&RunHost(cx), canonical_cwd, local_id) {
            runs::cancel_runs_of(&mut RunHost(cx), canonical_cwd, local_id);
            Self::maybe_arm_usage_limit_continue_on_error(canonical_cwd, local_id, &message, cx);
        }
        Self::fire_turn_watcher(canonical_cwd, local_id, Some(message.clone()), false, cx);
        Self::deliver_ephemeral_error(
            canonical_cwd,
            local_id,
            EphemeralFailure::Error(message),
            cx,
        );
        Self::evict_if_unused(canonical_cwd, cx);
    }

    fn handle_steer_finished(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        requeued: bool,
        cx: &mut App,
    ) {
        cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_inner(canonical_cwd, local_id, cx);
        });
        // The turn ended before the steer arrived: send it as the next prompt.
        if requeued {
            Self::dispatch_next_queued_prompt(canonical_cwd, local_id, cx);
        }
    }

    fn sync_account_hint(canonical_cwd: &Path, local_id: LocalSessionId, cx: &mut App) {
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
            && let Some(shared) = cx.try_global::<SharedAgentProfiles>()
            // A chat on its own "Use API key" choice signs in differently from its profile.
            && !shared
                .config
                .profile_by_id(&profile_id)
                .is_some_and(|profile| session.overrides_api_key(profile))
        {
            let provider = session.provider;
            let codex_usage =
                (provider == creso_agents::ProviderId::Codex).then(|| session.usage.clone());
            let mut updated = shared.config.clone();
            updated.update_account_hint(provider, Some(&profile_id), account_label);
            cx.update_global::<SharedAgentProfiles, _>(|shared, _| {
                shared.persist(updated);
            });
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
        cx: &mut App,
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
        let is_headless = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .is_some_and(|rt| !rt.is_window_open());
        if is_headless {
            Self::refresh_headless_git_async(canonical_cwd.to_path_buf(), cx);
        }
        Self::schedule_auto_park(local_id, canonical_cwd.to_path_buf(), cx);
    }

    fn schedule_auto_park(local_id: LocalSessionId, canonical_cwd: PathBuf, cx: &App) {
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
        cx: &mut App,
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
                let result = match (text, s.last_error.clone()) {
                    (None, Some(error)) => Err(EphemeralFailure::Error(error)),
                    (text, _) => Ok(text),
                };
                (s.owner_window_id, result)
            });

        let Some((owner_window_id, result)) = info else {
            return;
        };

        Self::discard_ephemeral_session(local_id, cx);

        if let Some(win_id) = owner_window_id {
            Self::notify_window_commit_result(win_id, local_id, result, cx);
        }
    }

    fn deliver_ephemeral_error(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        failure: EphemeralFailure,
        cx: &mut App,
    ) {
        if runs::fail_child(
            &mut RunHost(cx),
            canonical_cwd,
            local_id,
            failure.agent_text(),
        ) {
            return;
        }
        let owner_window_id = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .filter(|s| s.ephemeral)
            .and_then(|s| s.owner_window_id);

        let Some(win_id) = owner_window_id else {
            return;
        };
        Self::discard_ephemeral_session(local_id, cx);
        Self::notify_window_commit_result(win_id, local_id, Err(failure), cx);
    }

    fn notify_window_commit_result(
        owner_window_id: u64,
        local_id: LocalSessionId,
        result: EphemeralResult,
        cx: &mut App,
    ) {
        if let Some(host) = AgentHost::get(cx) {
            (host.ephemeral_result)(owner_window_id, local_id, result, cx);
        }
    }

    pub fn continue_prompt_queue(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        stop_reason: Option<&str>,
        cx: &mut App,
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
        cx: &mut App,
    ) -> Result<(), AgentError> {
        let local_id = Self::ensure_session_connected(cwd, local_id, cx);
        let Some(has_plan) = Self::with_session_mut(cwd, local_id, false, cx, |session| {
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
            Self::respond_plan(cwd, local_id, false, None, cx)
        } else {
            Ok(())
        };
        let result = plan_result.and_then(|()| {
            let Some(run_state) = Self::with_session_mut(cwd, local_id, false, cx, |session| {
                (session.send_now == Some(prompt_id)).then_some(session.run_state)
            })
            .flatten() else {
                return Ok(());
            };
            match run_state {
                AgentRunState::Working | AgentRunState::WaitingForApproval => {
                    Self::cancel_turn(cwd, local_id, cx)?;
                }
                AgentRunState::Connecting => {
                    Self::notify_workspace_windows(cwd, cx);
                }
                AgentRunState::Idle | AgentRunState::Error => {}
            }
            Self::dispatch_next_queued_prompt(cwd, local_id, cx);
            Ok(())
        });
        if result.is_err() {
            Self::with_session_mut(cwd, local_id, true, cx, |session| {
                if session.send_now == Some(prompt_id) {
                    session.send_now = None;
                }
            });
        }
        result
    }

    /// Sends one queued prompt into the running turn. The answer arrives as [`AgentEvent::SteerFinished`].
    ///
    /// # Errors
    /// Returns an error if the agent hub cannot deliver the queued prompt.
    pub fn steer_queued_prompt(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt_id: u64,
        cx: &mut App,
    ) -> Result<(), AgentError> {
        let Some(prompt) = Self::with_session_mut(cwd, local_id, true, cx, |s| {
            if let Some(t) = &s.target {
                t.location().ok()?;
            }
            let mut prompt = s.take_for_steer(prompt_id)?;
            if let Some(t) = &s.target {
                t.map_attachments(cwd, &mut prompt.attachments);
            }
            Some(prompt)
        })
        .flatten() else {
            return Ok(());
        };
        let sent = cx.global::<Self>().hub.steer_prompt(
            local_id,
            prompt.id,
            prompt.text,
            prompt.attachments,
        );
        if sent.is_err() {
            Self::with_session_mut(cwd, local_id, true, cx, |s| {
                s.finish_steer(prompt_id, SteerOutcome::Requeue);
            });
        }
        sent
    }

    pub fn dispatch_next_queued_prompt(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        let next_item = cx.update_global::<Self, _>(|reg, _| {
            let rt = reg.workspaces.get_mut(canonical_cwd)?;
            let s = rt.session_mut(local_id)?;
            if s.run_state.is_busy()
                || !s.hub_connected
                || s.rewinding
                || s.handoff_files == HandoffFiles::Collecting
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
        Self::with_session_mut(canonical_cwd, local_id, false, cx, |s| s.send_now = None);
        if Self::dispatch_prompt_now(canonical_cwd, local_id, &item.text, &item.attachments, cx) {
            cx.update_global::<Self, _>(|reg, cx| {
                if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    s.prompt_queue.remove(item.id);
                }
                // The send saved the chat while this prompt was still queued. Save again so a
                // restart does not send it twice.
                reg.persist_live_session_inner(canonical_cwd, local_id, cx);
            });
            Self::notify_workspace_windows(canonical_cwd, cx);
        }
    }

    fn pause_if_window_editing_queue_item(
        canonical_cwd: &Path,
        chat_id: &str,
        item_id: u64,
        cx: &mut App,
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
        cx: &mut App,
    ) -> bool {
        AgentHost::get(cx).is_some_and(|host| {
            (host.update_queue_edit)(
                canonical_cwd,
                chat_id,
                item_id,
                QueueEdit::Check { resume_queue },
                cx,
            )
        })
    }
}

/// Trims whitespace and removes an outer Markdown fence from an AI commit message.
pub fn sanitize_ai_commit_message(raw: &str) -> String {
    let mut text = raw.trim().to_owned();
    if let Some(rest) = text.strip_prefix("```") {
        text = rest
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric())
            .trim_start_matches('\n')
            .to_owned();
        if let Some(idx) = text.rfind("```") {
            text.truncate(idx);
        }
    }
    text.trim().to_owned()
}
