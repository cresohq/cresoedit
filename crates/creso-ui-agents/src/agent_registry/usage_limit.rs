//! Automatic same-chat `continue` after an agent hits a usage limit with a known reset time.
//!
//! Uses a single shared sleep-until-earliest-reset task on [`AgentRegistry`] (zero timers and
//! zero wakeups when no chat is waiting). Sleep chunks are capped at one minute so wall-clock
//! jumps across system suspend/resume still trigger promptly without per-second polling.

pub mod account_reset;
pub mod early_reset;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use creso_agents::{
    ChatMessageRole, LocalSessionId, PendingUsageLimitContinue, USAGE_LIMIT_CONTINUE_PROMPT,
    UsageLimitDecision, UsageLimitTurnInput, decide_usage_limit_continue,
};
use gpui_kit::{App, BorrowAppContext};
use jiff::ZonedDateTime;
use tracing::info;

use super::AgentRegistry;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use crate::host;

/// Maximum single sleep duration while at least one chat waits for a quota reset.
///
/// Guards against monotonic timers pausing during laptop sleep while avoiding per-second wakes.
const MAX_WAIT_SLEEP_CHUNK: Duration = Duration::from_secs(60);

/// Backoff when a waiting session is due (`send_at <= now`) but temporarily busy or rewinding,
/// preventing a 0 ms re-arm spin loop on the UI thread.
const DEFERRED_DUE_BACKOFF: Duration = Duration::from_secs(1);

impl AgentRegistry {
    /// Checks whether `error` is a usage limit with a known reset time and, if enabled and not
    /// managed by Creso Pilot, schedules a plain `continue` after the reset.
    pub(super) fn maybe_arm_usage_limit_continue_on_error(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        error: &str,
        cx: &mut App,
    ) -> bool {
        Self::maybe_arm_usage_limit_continue(canonical_cwd, local_id, Some(error), cx)
    }

    /// Checks whether a completed turn ended with an explicit usage-limit notice in the last
    /// assistant reply and, if enabled and not managed by Creso Pilot, schedules `continue`.
    pub(super) fn maybe_arm_usage_limit_continue_on_completed(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> bool {
        let errored = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(canonical_cwd))
            .and_then(|rt| rt.session(local_id))
            .is_some_and(|s| s.run_state == creso_agents::AgentRunState::Error);
        if errored {
            return false;
        }
        Self::maybe_arm_usage_limit_continue(canonical_cwd, local_id, None, cx)
    }

    /// Returns `true` when `local_id` currently has a pending usage-limit auto-continue.
    pub(super) fn has_usage_limit_continue(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &App,
    ) -> bool {
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(canonical_cwd))
            .and_then(|rt| rt.session(local_id))
            .is_some_and(|s| s.usage_limit_continue.is_some())
    }

    fn maybe_arm_usage_limit_continue(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        error: Option<&str>,
        cx: &mut App,
    ) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let enabled = host::config(cx).is_none_or(|config| config.continue_after_usage_limit);
        if !enabled {
            return false;
        }
        let chat_id = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .filter(|s| !s.ephemeral && s.usage_limit_continue.is_none())
            .map(|s| s.chat_id.clone());
        let Some(chat_id) = chat_id else {
            return false;
        };
        if Self::is_pilot_watched_chat(canonical_cwd, &chat_id, cx) {
            return false;
        }

        let now = ZonedDateTime::now();
        let armed = cx.update_global::<Self, Option<PendingUsageLimitContinue>>(|reg, _| {
            let session = reg
                .workspaces
                .get_mut(canonical_cwd)?
                .session_mut(local_id)?;
            arm_session_usage_limit_continue(session, enabled, error, &now)
        });
        if let Some(pending) = armed {
            info!(
                local_id,
                %chat_id,
                send_at_secs = pending.send_at_secs(),
                source = ?pending.source,
                "Scheduled automatic continue after usage limit reset"
            );
            Self::reschedule_usage_limit_timer(cx);
            return true;
        }
        false
    }

    /// Cancels a pending usage-limit auto-continue on `local_id`, if one is waiting.
    ///
    /// Fires any non-Pilot turn watcher as cancelled, updates the shared timer, and evicts the
    /// workspace runtime if nothing else keeps it alive.
    pub fn cancel_usage_limit_continue(cwd: &Path, local_id: LocalSessionId, cx: &mut App) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let cancelled = cx.update_global::<Self, bool>(|reg, _| {
            reg.workspaces
                .get_mut(&canonical_cwd)
                .and_then(|rt| rt.session_mut(local_id))
                .is_some_and(|session| session.usage_limit_continue.take().is_some())
        });
        if !cancelled {
            return false;
        }
        info!(local_id, "Cancelled waiting usage-limit continue");
        Self::fire_turn_watcher(&canonical_cwd, local_id, None, true, cx);
        Self::reschedule_usage_limit_timer(cx);
        Self::evict_if_unused(&canonical_cwd, cx);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        true
    }

    /// Clears a pending usage-limit auto-continue when a new turn begins on its own or rewinds.
    pub fn clear_usage_limit_continue(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        let cleared = Self::with_session_mut(canonical_cwd, local_id, false, cx, |s| {
            s.usage_limit_continue.take().is_some()
        }) == Some(true);
        if cleared {
            Self::reschedule_usage_limit_timer(cx);
        }
    }

    /// Cancels a waiting usage-limit continue and returns `true` when the session is not busy
    /// (so callers do not also need to send a hub `cancel_turn` RPC).
    pub(super) fn cancel_usage_limit_continue_if_idle(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> bool {
        let cancelled = Self::cancel_usage_limit_continue(canonical_cwd, local_id, cx);
        if !cancelled {
            return false;
        }
        !cx.global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .is_some_and(|s| s.hub_connected && s.run_state.is_busy())
    }

    /// Cancels every waiting usage-limit auto-continue across all workspaces (called when the
    /// user turns off "Continue after usage limit" in Settings → Agents).
    pub fn cancel_all_usage_limit_continues(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let cleared: Vec<(PathBuf, LocalSessionId)> = cx.update_global::<Self, _>(|reg, _| {
            let mut cleared = Vec::new();
            for (cwd, runtime) in &mut reg.workspaces {
                for session in &mut runtime.sessions {
                    if session.usage_limit_continue.take().is_some() {
                        cleared.push((cwd.clone(), session.local_id));
                    }
                }
            }
            reg.usage_limit_timer_task = None;
            cleared
        });
        Self::rearm_early_reset_watch(cx);
        if cleared.is_empty() {
            return;
        }
        let mut touched_cwds: Vec<PathBuf> = Vec::new();
        for (cwd, local_id) in cleared {
            Self::fire_turn_watcher(&cwd, local_id, None, true, cx);
            if !touched_cwds.contains(&cwd) {
                touched_cwds.push(cwd);
            }
        }
        for cwd in touched_cwds {
            Self::evict_if_unused(&cwd, cx);
            Self::notify_workspace_windows(&cwd, cx);
        }
    }

    /// Arms or cancels the single shared timer to sleep until the earliest waiting reset time.
    pub(super) fn reschedule_usage_limit_timer(cx: &mut App) {
        Self::reschedule_usage_limit_timer_with_floor(Duration::ZERO, cx);
    }

    fn reschedule_usage_limit_timer_with_floor(min_delay: Duration, cx: &mut App) {
        Self::rearm_early_reset_watch(cx);
        let Some(earliest) = cx
            .try_global::<Self>()
            .and_then(|reg| earliest_usage_limit_send_at(reg.workspaces.values()))
        else {
            if cx
                .try_global::<Self>()
                .is_some_and(|reg| reg.usage_limit_timer_task.is_some())
            {
                cx.update_global::<Self, _>(|reg, _| reg.usage_limit_timer_task = None);
            }
            return;
        };
        let sleep_for = next_sleep_duration(earliest, SystemTime::now()).max(min_delay);
        let task = cx.spawn(async move |cx| {
            cx.background_executor().timer(sleep_for).await;
            cx.update(Self::handle_usage_limit_timer_tick);
        });
        cx.update_global::<Self, _>(|reg, _| reg.usage_limit_timer_task = Some(task));
    }

    fn handle_usage_limit_timer_tick(cx: &mut App) {
        let deferred = Self::drain_due_usage_limit_continues(cx);
        let floor = if deferred {
            DEFERRED_DUE_BACKOFF
        } else {
            Duration::ZERO
        };
        Self::reschedule_usage_limit_timer_with_floor(floor, cx);
    }

    fn drain_due_usage_limit_continues(cx: &mut App) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let now = SystemTime::now();
        let (ready, deferred) = cx.update_global::<Self, _>(|reg, _| {
            let mut ready = Vec::new();
            let mut deferred = false;
            for (cwd, runtime) in &mut reg.workspaces {
                for session in &mut runtime.sessions {
                    if queue_due_usage_limit_continue(session, now) {
                        ready.push((cwd.clone(), session.local_id));
                    } else if session
                        .usage_limit_continue
                        .as_ref()
                        .is_some_and(|pending| pending.send_at <= now)
                    {
                        deferred = true;
                    }
                }
            }
            (ready, deferred)
        });
        for (cwd, local_id) in ready {
            info!(
                local_id,
                cwd = %cwd.display(),
                "Usage limit reset reached; sending continue"
            );
            Self::start_prompt_queue(&cwd, local_id, cx);
        }
        deferred
    }
}

/// Pure helper: evaluates whether `session` should wait after a usage limit and arms it in place.
pub(super) fn arm_session_usage_limit_continue(
    session: &mut AgentSessionState,
    enabled: bool,
    error: Option<&str>,
    now: &ZonedDateTime,
) -> Option<PendingUsageLimitContinue> {
    if session.ephemeral || session.usage_limit_continue.is_some() {
        return None;
    }
    let last_assistant = last_non_empty_assistant_text(session);
    let input = match error {
        Some(error) => UsageLimitTurnInput::Error {
            error,
            last_assistant_text: last_assistant,
        },
        None => UsageLimitTurnInput::Completed {
            last_assistant_text: last_assistant?,
        },
    };
    match decide_usage_limit_continue(enabled, input, &session.usage, now) {
        UsageLimitDecision::Wait(pending) => {
            session.usage_limit_continue = Some(pending.clone());
            Some(pending)
        }
        UsageLimitDecision::Ignore | UsageLimitDecision::GiveUpNoResetTime => None,
    }
}

/// Pure helper: when `session`'s pending usage-limit continue is due, clears it and places a plain
/// `continue` at the front of `prompt_queue`.
pub(super) fn queue_due_usage_limit_continue(
    session: &mut AgentSessionState,
    now: SystemTime,
) -> bool {
    if session.rewinding || session.run_state.is_busy() {
        return false;
    }
    let due = session
        .usage_limit_continue
        .as_ref()
        .is_some_and(|pending| pending.send_at <= now);
    if !due {
        return false;
    }
    session.usage_limit_continue = None;
    session
        .prompt_queue
        .enqueue_front(String::from(USAGE_LIMIT_CONTINUE_PROMPT), Vec::new());
    true
}

pub(in crate::agent_registry) fn last_non_empty_assistant_text(
    session: &AgentSessionState,
) -> Option<&str> {
    session
        .messages
        .iter()
        .rev()
        .take_while(|msg| msg.role != ChatMessageRole::User)
        .find(|msg| msg.role == ChatMessageRole::Assistant && !msg.text.trim().is_empty())
        .map(|msg| msg.text.as_str())
}

fn earliest_usage_limit_send_at<'a>(
    workspaces: impl IntoIterator<Item = &'a super::WorkspaceAgentRuntime>,
) -> Option<SystemTime> {
    workspaces
        .into_iter()
        .flat_map(|rt| rt.sessions.iter())
        .filter_map(|session| session.usage_limit_continue.as_ref().map(|p| p.send_at))
        .min()
}

fn next_sleep_duration(earliest: SystemTime, now: SystemTime) -> Duration {
    earliest
        .duration_since(now)
        .unwrap_or(Duration::ZERO)
        .min(MAX_WAIT_SLEEP_CHUNK)
}

#[cfg(test)]
mod tests;
