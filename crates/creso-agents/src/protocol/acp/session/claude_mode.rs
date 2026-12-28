//! Sets Claude Code's permission mode from CresoEdit's approval mode (see [`crate::claude_mode`]).

use std::time::Duration;

use async_channel::Sender;
use serde_json::{Value, json};
use tracing::warn;

use super::super::mapping::parse_acp_config_options;
use super::AcpEventLoopState;
use crate::claude_mode::{
    ClaudeModeSync, MODE_ERROR, MODE_OPTION_ID, MODE_STUCK, PLAN_MODE, claude_mode_option,
    current_mode_update, is_plan_active,
};
use crate::hub::SessionLaunchSpec;
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AgentError, AgentEvent, ApprovalMode, ConfigOption, LocalSessionId, ProviderId};

const SET_MODE_TIMEOUT: Duration = Duration::from_secs(10);

/// The mode sync of a chat whose permission mode CresoEdit drives (a Claude Code chat that is
/// not a one-shot text turn), with the mode already set, and the error to show once the chat is
/// connected when it could not be set.
pub(super) fn start_claude_mode(
    spec: &SessionLaunchSpec,
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    options: &mut Vec<ConfigOption>,
) -> (Option<ClaudeModeSync>, Option<String>) {
    let mut sync = (spec.provider == ProviderId::Claude
        && !spec.oneshot_text
        && spec.access != crate::SessionAccess::ReadOnly)
        .then(|| ClaudeModeSync::new(spec.approval_mode));
    let error = apply_initial_claude_mode(remote_session_id, rpc, options, sync.as_mut());
    (sync, error)
}

/// A read-only session never syncs with workspace approval changes. Require confirmation
/// of plan mode before each prompt, even on an already connected follow-up session.
pub(super) fn require_plan_mode(
    rpc: &JsonRpcProcess,
    remote_session_id: &str,
) -> Result<(), AgentError> {
    let (options, _) = set_mode(rpc, remote_session_id, PLAN_MODE)?;
    if claude_mode_option(&options).is_some_and(is_plan_active) {
        Ok(())
    } else {
        Err(AgentError::Protocol(String::from(
            "Claude Code did not confirm plan mode for this read-only task.",
        )))
    }
}

/// Sets the mode while the session opens, before the chat shows as connected, and updates
/// `options` with Claude's answer. Returns the error to show once the chat is connected when the
/// mode could not be set; the sync then tries again on Claude's next report or the next command.
fn apply_initial_claude_mode(
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    options: &mut Vec<ConfigOption>,
    sync: Option<&mut ClaudeModeSync>,
) -> Option<String> {
    let sync = sync?;
    sync.observe(options);
    let value = sync.next_request()?;
    match set_mode(rpc, remote_session_id, value) {
        Ok((updated, _)) if updated.is_empty() => {
            if let Some(opt) = options.iter_mut().find(|opt| opt.id == MODE_OPTION_ID) {
                value.clone_into(&mut opt.current_value);
            }
            sync.applied(value);
            None
        }
        Ok((updated, _)) => {
            sync.observe_answer(&updated);
            *options = updated;
            None
        }
        Err(err) => {
            warn!(mode = value, error = %err, "Claude Code permission mode not set on connect");
            sync.retry();
            Some(mode_error(value, &err))
        }
    }
}

fn mode_error(value: &str, err: &AgentError) -> String {
    format!("{MODE_ERROR} '{value}' mode: {err}")
}

/// Records a mode Claude reported in a `current_mode_update` of the main session.
pub(super) fn observe_current_mode(update: &Value, state: &mut AcpEventLoopState) {
    if let Some(sync) = state.claude_mode.as_mut()
        && let Some(mode) = current_mode_update(update)
    {
        sync.observe_mode(mode);
    }
}

/// The approval mode of a running chat changed: Claude switches to the matching mode now, or when
/// it leaves plan mode.
pub(super) fn change_approval_mode(
    local_id: LocalSessionId,
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    state: &mut AcpEventLoopState,
    mode: ApprovalMode,
    event_tx: &Sender<AgentEvent>,
) {
    if let Some(sync) = state.claude_mode.as_mut() {
        sync.set_approval(mode);
    }
    resync_claude_mode(local_id, remote_session_id, rpc, state, event_tx);
}

/// Sets the mode the sync asks for on a running session and reports Claude's new options.
pub(super) fn resync_claude_mode(
    local_id: LocalSessionId,
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    state: &mut AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    let Some(sync) = state.claude_mode.as_mut() else {
        return;
    };
    let Some(value) = sync.next_request() else {
        if let Some((current, target)) = sync.take_stuck() {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: format!(
                    "{MODE_STUCK} '{current}' mode instead of '{target}', which the approval mode names"
                ),
            });
        }
        return;
    };
    match set_mode(rpc, remote_session_id, value) {
        Ok((updated, _)) if updated.is_empty() => sync.applied(value),
        Ok((mut updated, at)) => {
            state.options_at = at;
            sync.observe_answer(&updated);
            if let Some(chat) = &state.server {
                chat.restrict_update(&mut updated);
            }
            let _ = event_tx.send_blocking(AgentEvent::ConfigOptionsUpdated {
                local_id,
                options: updated,
            });
        }
        Err(err) => {
            sync.retry();
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: mode_error(value, &err),
            });
        }
    }
}

/// Sets the mode and returns the options Claude answers with and the place of its answer.
fn set_mode(
    rpc: &JsonRpcProcess,
    remote_session_id: &str,
    value: &str,
) -> Result<(Vec<ConfigOption>, u64), AgentError> {
    rpc.call_at(
        "session/set_config_option",
        &json!({
            "sessionId": remote_session_id,
            "configId": MODE_OPTION_ID,
            "value": value,
        }),
        SET_MODE_TIMEOUT,
    )
    .map(|(val, at)| (parse_acp_config_options(&val), at))
}
