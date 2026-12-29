//! Projects whose folder is missing while they are loaded, for example on an unplugged drive.
//!
//! Their chats are loaded like any others, so that a later save never replaces them with an
//! empty list. Only the work that would start by itself waits for the folder.

use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_agents::{LocalSessionId, StoredChat};

use super::persistence::workspace_dir_exists;
use super::{AgentRegistry, WorkspaceAgentRuntime};
use crate::agent_panel::AgentSessionState;
use crate::context::Cx;

/// How often a missing folder is looked for again.
const FOLDER_CHECK_INTERVAL: Duration = Duration::from_secs(30);

impl WorkspaceAgentRuntime {
    /// What to save for `session`. A queue that waits for the folder or for a new
    /// version stays marked as running.
    pub(super) fn to_stored(&self, session: &AgentSessionState) -> StoredChat {
        let mut stored = session.to_stored_chat(false);
        stored.queue.resume |= self.holds_queue(session);
        stored
    }

    fn holds_queue(&self, session: &AgentSessionState) -> bool {
        let held = (self.held_queues.contains(&session.local_id) && !session.hub_connected)
            || self.held_for_change.contains(&session.local_id);
        held && !session.prompt_queue.is_empty()
    }
}

impl AgentRegistry {
    /// Sends the queues of `chats` once the missing folder of `canonical_cwd` is back.
    /// Planned messages follow by themselves.
    pub(super) fn wait_for_folder(
        canonical_cwd: PathBuf,
        chats: Vec<LocalSessionId>,
        cx: &mut Cx<'_>,
    ) {
        cx.update_global::<Self, _>(|registry, _| {
            if let Some(runtime) = registry.workspaces.get_mut(&canonical_cwd) {
                runtime.held_queues = chats;
            }
        });
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(FOLDER_CHECK_INTERVAL).await;
                let waits = cx.update(|cx| {
                    cx.try_global::<Self>()
                        .and_then(|registry| registry.workspaces.get(&canonical_cwd))
                        .is_some_and(|runtime| !runtime.root_dir_exists)
                });
                if !waits {
                    return;
                }
                let folder = canonical_cwd.clone();
                let exists = cx
                    .background_executor()
                    .spawn(async move { workspace_dir_exists(&folder) })
                    .await;
                if exists {
                    cx.update(|cx| Self::folder_is_back(&canonical_cwd, cx));
                    return;
                }
            }
        })
        .detach();
    }

    fn folder_is_back(canonical_cwd: &Path, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let queues = cx.update_global::<Self, _>(|registry, _| {
            let Some(runtime) = registry.workspaces.get_mut(canonical_cwd) else {
                return Vec::new();
            };
            runtime.root_dir_exists = true;
            let held = runtime.sessions.iter();
            let queues: Vec<_> = held
                .filter(|session| runtime.holds_queue(session))
                .map(|session| session.local_id)
                .collect();
            runtime.held_queues.clear();
            queues
        });
        for local_id in queues {
            Self::start_prompt_queue(canonical_cwd, local_id, cx);
        }
        Self::ensure_timer_running(cx);
    }
}
