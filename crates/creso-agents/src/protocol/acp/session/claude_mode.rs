//! Sets Claude Code's permission mode from CresoEdit's approval mode (see [`crate::claude_mode`]).

use std::time::Duration;

use async_channel::Sender;
use serde_json::json;
use tracing::warn;

use super::super::mapping::parse_acp_config_options;
use super::AcpEventLoopState;
use crate::claude_mode::{ClaudeModeSync, MODE_OPTION_ID};
use crate::hub::SessionLaunchSpec;
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AgentError, AgentEvent, ApprovalMode, ConfigOption, LocalSessionId, ProviderId};

const SET_MODE_TIMEOUT: Duration = Duration::from_secs(10);

/// The mode sync of a chat whose permission mode CresoEdit drives: a Claude Code chat that is not
/// a one-shot text turn.
pub(super) fn claude_mode_sync(spec: &SessionLaunchSpec) -> Option<ClaudeModeSync> {
    (spec.provider == ProviderId::Claude && !spec.oneshot_text)
        .then(|| ClaudeModeSync::new(spec.approval_mode))
}

/// Sets the mode while the session opens, before the chat shows as connected, and updates
/// `options` with Claude's answer.
pub(super) fn apply_initial_claude_mode(
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    options: &mut Vec<ConfigOption>,
    sync: Option<&mut ClaudeModeSync>,
) {
    let Some(sync) = sync else {
        return;
    };
    sync.observe(options);
    let Some(value) = sync.next_request() else {
        return;
    };
    match set_mode(rpc, remote_session_id, value) {
        Ok(updated) if updated.is_empty() => {
            if let Some(opt) = options.iter_mut().find(|opt| opt.id == MODE_OPTION_ID) {
                value.clone_into(&mut opt.current_value);
            }
            sync.applied(value);
        }
        Ok(updated) => {
            sync.observe(&updated);
            *options = updated;
        }
        Err(err) => warn!(
            mode = value,
            error = %err,
            "Claude Code permission mode could not be set on connect"
        ),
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
        return;
    };
    match set_mode(rpc, remote_session_id, value) {
        Ok(updated) if updated.is_empty() => sync.applied(value),
        Ok(mut updated) => {
            sync.observe(&updated);
            if let Some(chat) = &state.ollama {
                chat.restrict_update(&mut updated);
            }
            let _ = event_tx.send_blocking(AgentEvent::ConfigOptionsUpdated {
                local_id,
                options: updated,
            });
        }
        Err(err) => {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: format!("Could not switch Claude Code to its '{value}' mode: {err}"),
            });
        }
    }
}

fn set_mode(
    rpc: &JsonRpcProcess,
    remote_session_id: &str,
    value: &str,
) -> Result<Vec<ConfigOption>, AgentError> {
    rpc.call(
        "session/set_config_option",
        &json!({
            "sessionId": remote_session_id,
            "configId": MODE_OPTION_ID,
            "value": value,
        }),
        SET_MODE_TIMEOUT,
    )
    .map(|val| parse_acp_config_options(&val))
}
