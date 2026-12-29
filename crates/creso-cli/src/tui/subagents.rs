//! How delegated subagents show up in the terminal chat: their permission requests, the turns
//! their results start, and the switch that allows them.

use std::path::Path;

use creso_agents::{LocalSessionId, PermissionRequest};

use super::app::{AppAction, TranscriptItem, TuiApp};
use crate::delegation::CliDelegationHost;

/// Shows what the subagents of chat session `local_id` need or changed since the last call.
pub(super) fn sync_subagents(
    app: &mut TuiApp,
    delegation: &mut CliDelegationHost<'_>,
    local_id: LocalSessionId,
) -> Vec<AppAction> {
    if delegation.take_woke() {
        app.items.push(TranscriptItem::Notice(String::from(
            "Background subagents finished. The agent looks at their results.",
        )));
        app.start_turn();
    }
    app.show_subagent_request(delegation.subagent_request(local_id))
}

impl TuiApp {
    /// Makes `request` the only subagent request in the prompt queue. The flag tells whether it
    /// comes from a read-only subagent, whose requests are never approved automatically.
    fn show_subagent_request(
        &mut self,
        request: Option<(PermissionRequest, bool)>,
    ) -> Vec<AppAction> {
        let shown = request.as_ref().map(|(shown, _)| shown.request_id.as_str());
        if self.prompts.keep_subagent_request(shown) {
            self.focus_front_prompt();
        }
        match request {
            Some((request, _)) if self.prompts.has_permission(&request.request_id) => Vec::new(),
            Some((request, true)) => {
                self.queue_permission(&request);
                Vec::new()
            }
            Some((request, false)) => self.handle_permission_requested(&request, true),
            None => Vec::new(),
        }
    }
}

pub(super) fn respond_permission(
    delegation: &mut CliDelegationHost<'_>,
    cwd: &Path,
    local_id: LocalSessionId,
    request_id: String,
    option_id: String,
) {
    if creso_agents::delegation::answer_routed_permission(
        delegation,
        cwd,
        local_id,
        &request_id,
        option_id.clone(),
    )
    .is_none()
    {
        delegation.settle_primary_permission(local_id, &request_id);
        let _ = delegation
            .hub
            .respond_permission(local_id, request_id, option_id);
    }
}

pub(super) fn set_delegation(
    delegation: &mut CliDelegationHost<'_>,
    local_id: LocalSessionId,
    enabled: bool,
    has_bridge: bool,
    app: &mut TuiApp,
) {
    if enabled && !has_bridge {
        app.items.push(TranscriptItem::Notice(String::from(
            "Delegation tools are only attached at startup. Restart with `cresocli --delegate` to enable subagents.",
        )));
    } else if let Some(record) = delegation
        .sessions
        .iter_mut()
        .find(|s| s.local_id == local_id)
    {
        record.delegation.enabled = enabled;
        app.delegation_enabled = enabled;
        let state = if enabled { "on" } else { "off" };
        app.items
            .push(TranscriptItem::Notice(format!("Delegation {state}.")));
    }
}

#[cfg(test)]
mod tests;
