//! Revision-tracked background persistence for workspace agent chat stores.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use creso_agents::WorkspaceChatStore;
use gpui_kit::App;
use tracing::warn;

/// Coalesces rapid chat-store snapshots per workspace path so an older write can never overwrite a
/// newer snapshot.
#[derive(Default)]
pub(crate) struct ChatPersistenceTracker {
    next_revision: u64,
    saved_revisions: Arc<Mutex<HashMap<PathBuf, u64>>>,
}

impl ChatPersistenceTracker {
    /// Schedules an asynchronous atomic write of `snapshot` for `cwd`.
    pub(crate) fn persist_async(&mut self, cwd: PathBuf, snapshot: WorkspaceChatStore, cx: &App) {
        self.next_revision = self.next_revision.saturating_add(1);
        let revision = self.next_revision;
        let saved = Arc::clone(&self.saved_revisions);
        cx.background_executor()
            .spawn(async move {
                save_chat_snapshot(&snapshot, &cwd, revision, &saved);
            })
            .detach();
    }

    /// Synchronously writes `snapshot` for `cwd` (used during `⌘Q` or runtime eviction).
    pub(crate) fn flush_sync(&mut self, cwd: &Path, snapshot: &WorkspaceChatStore) {
        self.next_revision = self.next_revision.saturating_add(1);
        save_chat_snapshot(snapshot, cwd, self.next_revision, &self.saved_revisions);
    }
}

fn save_chat_snapshot(
    snapshot: &WorkspaceChatStore,
    cwd: &Path,
    revision: u64,
    saved_revisions: &Mutex<HashMap<PathBuf, u64>>,
) {
    let Ok(mut guard) = saved_revisions.lock() else {
        warn!("Workspace agent chat save lock is poisoned");
        return;
    };
    let saved = guard.entry(cwd.to_path_buf()).or_default();
    if revision > *saved {
        match snapshot.save_for_workspace(cwd) {
            Ok(()) => *saved = revision,
            Err(err) => {
                warn!(
                    error = %err,
                    message = %crate::user_error::user_message(
                        crate::user_error::ErrorDomain::Agent,
                        format!("could not save chat ({err})")
                    ),
                    "Failed to persist workspace agent chat store"
                );
            }
        }
    }
}
