//! Places extensions provide for the agents of chats. The editor runs the extensions and reports
//! what happens to a place; a restored binding alone can never launch a CLI.

use std::path::Path;

use super::AgentRegistry;
use crate::agent_panel::AgentSessionState;
use crate::context::Cx;
use crate::words::ChatError;
use creso_agents::LocalSessionId;
use creso_extension_api::targets::{Phase, Status};

impl AgentSessionState {
    /// The working directory of the chat's target, when it has one, or why it cannot be used.
    pub fn target_folder(&self) -> Option<Result<&Path, ChatError>> {
        Some(self.info().target.as_ref()?.location())
    }

    /// Whether the chat runs in a target that was not closed.
    #[must_use]
    pub fn has_live_target(&self) -> bool {
        self.target.as_ref().is_some_and(|target| target.live)
    }
}

impl AgentRegistry {
    /// The target of a chat reports `next`. An agent in it stops unless it is ready.
    pub fn target_status(cwd: &Path, id: LocalSessionId, next: Status, cx: &mut Cx<'_>) {
        let active = cx.update_global::<Self, _>(|reg, _| {
            let s = reg.workspaces.get_mut(cwd)?.session_mut(id)?;
            let t = s.target.as_mut().filter(|target| target.live)?;
            let stop = next.state != Phase::Ready;
            t.live = next.state != Phase::Ended;
            t.state = next.state;
            t.message = next.message;
            if stop {
                s.mark_parked();
                reg.close_hub_session(id);
            }
            Some(())
        });
        if active.is_some() {
            Self::evict_if_unused(cwd, cx);
        }
    }
}
