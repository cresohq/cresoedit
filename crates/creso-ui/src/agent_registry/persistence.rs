//! Revision-tracked background persistence for workspace agent chat stores.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use creso_agents::WorkspaceChatStore;
use gpui_kit::App;
use tracing::warn;

/// Minimum gap between crash-recovery checkpoints while a turn is still streaming.
const STREAM_PERSIST_MIN_INTERVAL: Duration = Duration::from_secs(2);

/// Coalesces rapid chat-store snapshots per workspace path so an older write can never overwrite a
/// newer snapshot.
#[derive(Default)]
pub(crate) struct ChatPersistenceTracker {
    next_revision: u64,
    saved_revisions: Arc<Mutex<HashMap<PathBuf, u64>>>,
    last_scheduled: HashMap<PathBuf, Instant>,
}

impl ChatPersistenceTracker {
    /// Schedules an asynchronous atomic write of `snapshot` for `cwd`.
    pub(crate) fn persist_async(&mut self, cwd: PathBuf, snapshot: WorkspaceChatStore, cx: &App) {
        self.schedule(cwd, snapshot, cx);
    }

    /// Like [`Self::persist_async`], but skips scheduling when `cwd` was written recently.
    ///
    /// Used while a turn is still streaming so a crash keeps recent transcript without writing on
    /// every token delta.
    pub(crate) fn persist_async_throttled(
        &mut self,
        cwd: PathBuf,
        snapshot: WorkspaceChatStore,
        cx: &App,
    ) -> bool {
        if !should_schedule_stream_persist(self.last_scheduled.get(&cwd), Instant::now()) {
            return false;
        }
        self.schedule(cwd, snapshot, cx);
        true
    }

    /// Synchronously writes `snapshot` for `cwd` (used during `⌘Q` or runtime eviction).
    pub(crate) fn flush_sync(&mut self, cwd: &Path, snapshot: &WorkspaceChatStore) {
        self.last_scheduled
            .insert(cwd.to_path_buf(), Instant::now());
        self.next_revision = self.next_revision.saturating_add(1);
        save_chat_snapshot(snapshot, cwd, self.next_revision, &self.saved_revisions);
    }

    fn schedule(&mut self, cwd: PathBuf, snapshot: WorkspaceChatStore, cx: &App) {
        self.last_scheduled.insert(cwd.clone(), Instant::now());
        self.next_revision = self.next_revision.saturating_add(1);
        let revision = self.next_revision;
        let saved = Arc::clone(&self.saved_revisions);
        cx.background_executor()
            .spawn(async move {
                save_chat_snapshot(&snapshot, &cwd, revision, &saved);
            })
            .detach();
    }
}

fn should_schedule_stream_persist(last_scheduled: Option<&Instant>, now: Instant) -> bool {
    last_scheduled.is_none_or(|last| now.duration_since(*last) >= STREAM_PERSIST_MIN_INTERVAL)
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

#[cfg(test)]
mod tests {
    use super::{STREAM_PERSIST_MIN_INTERVAL, should_schedule_stream_persist};
    use std::time::{Duration, Instant};

    #[test]
    fn stream_checkpoints_wait_for_the_throttle_window() {
        let start = Instant::now();
        assert!(should_schedule_stream_persist(None, start));
        assert!(!should_schedule_stream_persist(Some(&start), start));
        let before_window = (start + STREAM_PERSIST_MIN_INTERVAL)
            .checked_sub(Duration::from_millis(1))
            .unwrap_or(start);
        assert!(!should_schedule_stream_persist(Some(&start), before_window));
        assert!(should_schedule_stream_persist(
            Some(&start),
            start + STREAM_PERSIST_MIN_INTERVAL
        ));
    }
}
