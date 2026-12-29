//! Revision-tracked, single-flight coalesced background persistence for workspace agent chat stores.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use creso_agents::{AgentError, ChatStorePersistSnapshot, WorkspaceChatStore};
use creso_kit::App;
use tracing::warn;

/// Minimum gap between crash-recovery checkpoints while a turn is still streaming.
///
/// Turn boundaries (`Connected`, `TitleChanged`, `WaitForApproval`, `TurnCompleted`, `Exited`) and
/// application quit still flush immediately, so a 15-second streaming cadence preserves recent
/// transcript without churning disk writes.
const STREAM_PERSIST_MIN_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Default)]
struct WorkspaceSaveSlot {
    saved_revision: u64,
    in_flight: bool,
    pending: Option<(u64, ChatStorePersistSnapshot)>,
    writer: Arc<Mutex<()>>,
}

/// Coalesces rapid chat-store snapshots per workspace path so an older write can never overwrite a
/// newer snapshot and at most one background write runs per workspace at a time.
pub(super) struct ChatPersistenceTracker {
    /// Folder the chats of every workspace are saved in.
    store_dir: PathBuf,
    next_revision: u64,
    slots: Arc<Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>>,
    last_scheduled: HashMap<PathBuf, Instant>,
}

impl ChatPersistenceTracker {
    pub(super) fn new(store_dir: PathBuf) -> Self {
        Self {
            store_dir,
            next_revision: 0,
            slots: Arc::default(),
            last_scheduled: HashMap::new(),
        }
    }

    /// Folder the chats of every workspace are saved in.
    pub(super) fn store_dir(&self) -> &Path {
        &self.store_dir
    }

    /// Returns `true` when enough time has elapsed since the last scheduled write for `cwd` to
    /// take a new streaming crash-recovery checkpoint.
    ///
    /// Callers MUST check this before materializing `StoredChat` / taking a persistence snapshot
    /// so throttled streaming deltas perform zero allocations on the UI thread.
    #[must_use]
    pub(super) fn can_schedule_stream_persist(&self, cwd: &Path) -> bool {
        should_schedule_stream_persist(self.last_scheduled.get(cwd), Instant::now())
    }

    /// Schedules an asynchronous, single-flight coalesced atomic write of `snapshot` for `cwd`.
    pub(super) fn persist_async(
        &mut self,
        cwd: PathBuf,
        snapshot: ChatStorePersistSnapshot,
        cx: &App,
    ) {
        self.schedule(cwd, snapshot, cx);
    }

    /// Like [`Self::persist_async`], but skips scheduling when `cwd` was written recently.
    ///
    /// Used while a turn is still streaming so a crash keeps recent transcript without writing on
    /// every token delta.
    pub(super) fn persist_async_throttled(
        &mut self,
        cwd: PathBuf,
        snapshot: ChatStorePersistSnapshot,
        cx: &App,
    ) -> bool {
        if !self.can_schedule_stream_persist(&cwd) {
            return false;
        }
        self.schedule(cwd, snapshot, cx);
        true
    }

    /// Synchronously writes `snapshot` for `cwd` during application shutdown.
    pub(super) fn flush_sync(&mut self, cwd: &Path, snapshot: ChatStorePersistSnapshot) {
        self.last_scheduled
            .insert(cwd.to_path_buf(), Instant::now());
        self.next_revision = self.next_revision.saturating_add(1);
        let revision = self.next_revision;
        flush_chat_snapshot_sync(snapshot, (&self.store_dir, cwd), revision, &self.slots);
    }

    /// Waits for queued writes from workspaces whose runtimes have already been evicted.
    pub(super) fn flush_pending(&self) {
        let paths: Vec<_> = self.slots.lock().map_or_else(
            |_| Vec::new(),
            |slots| {
                slots
                    .iter()
                    .filter(|(_, slot)| slot.in_flight || slot.pending.is_some())
                    .map(|(cwd, _)| cwd.clone())
                    .collect()
            },
        );
        for cwd in paths {
            if let Err(err) = with_workspace_writer(&self.slots, &cwd, || {
                drain_workspace_saves(&self.slots, &self.store_dir, &cwd)
            }) {
                log_save_failure(&err);
            }
        }
    }

    /// Resolves once every queued write for `cwd` is on disk, or with why it could not be saved.
    pub(super) fn settle_task(
        &self,
        cwd: PathBuf,
        cx: &App,
    ) -> creso_kit::Task<Result<(), AgentError>> {
        let slots = Arc::clone(&self.slots);
        let store_dir = self.store_dir.clone();
        cx.background_executor().spawn(async move {
            with_workspace_writer(&slots, &cwd, || {
                drain_workspace_saves(&slots, &store_dir, &cwd)
            })
        })
    }

    /// Loads a workspace after its queued writes have finished, including after a quick reopen.
    pub(super) fn load_task(
        &self,
        cwd: PathBuf,
        cx: &App,
    ) -> creso_kit::Task<(bool, WorkspaceChatStore)> {
        let slots = Arc::clone(&self.slots);
        let store_dir = self.store_dir.clone();
        cx.background_executor()
            .spawn(async move { load_workspace(&slots, &store_dir, &cwd) })
    }

    fn schedule(&mut self, cwd: PathBuf, snapshot: ChatStorePersistSnapshot, cx: &App) {
        self.last_scheduled.insert(cwd.clone(), Instant::now());
        self.next_revision = self.next_revision.saturating_add(1);
        let revision = self.next_revision;

        let should_spawn = enqueue_workspace_save(&self.slots, &cwd, revision, snapshot);
        if !should_spawn {
            return;
        }

        let slots = Arc::clone(&self.slots);
        let store_dir = self.store_dir.clone();
        cx.background_executor()
            .spawn(async move {
                let result = with_workspace_writer(&slots, &cwd, || {
                    drain_workspace_saves(&slots, &store_dir, &cwd)
                });
                if let Err(err) = result {
                    log_save_failure(&err);
                }
            })
            .detach();
    }
}

/// Whether the project folder `cwd` is there, off the UI thread.
///
/// The chats of an SSH project are stored on this computer, so they are there whether or not its
/// host is connected.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(super) fn workspace_dir_exists(cwd: &Path) -> bool {
    creso_ssh::is_remote(cwd) || cwd.is_dir()
}

/// Whether the project folder exists, and its chats from `store_dir`.
fn load_workspace(
    slots: &Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>,
    store_dir: &Path,
    cwd: &Path,
) -> (bool, WorkspaceChatStore) {
    if !workspace_dir_exists(cwd) {
        return (false, WorkspaceChatStore::default());
    }
    let loaded = with_workspace_writer(slots, cwd, || {
        drain_workspace_saves(slots, store_dir, cwd)?;
        Ok(WorkspaceChatStore::load_from(store_dir, cwd))
    })
    .unwrap_or_else(|err| WorkspaceChatStore::unavailable(&err));
    (true, loaded)
}

fn should_schedule_stream_persist(last_scheduled: Option<&Instant>, now: Instant) -> bool {
    last_scheduled.is_none_or(|last| now.duration_since(*last) >= STREAM_PERSIST_MIN_INTERVAL)
}

/// Queues `(revision, snapshot)` for `cwd`, coalescing with any older pending snapshot while
/// preserving any unsaved archive payload.
///
/// Returns `true` if the caller must spawn the single-flight drain worker for `cwd`.
fn enqueue_workspace_save(
    slots: &Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>,
    cwd: &Path,
    revision: u64,
    mut snapshot: ChatStorePersistSnapshot,
) -> bool {
    let Ok(mut guard) = slots.lock() else {
        warn!("Workspace agent chat save lock is poisoned");
        return false;
    };
    let slot = guard.entry(cwd.to_path_buf()).or_default();
    if revision <= slot.saved_revision {
        return false;
    }
    let replace_pending = slot
        .pending
        .as_ref()
        .is_none_or(|(pending_rev, _)| revision > *pending_rev);
    if replace_pending {
        if let Some((_, older)) = slot.pending.take() {
            snapshot.preserve_unsaved_archive_from(older);
        }
        slot.pending = Some((revision, snapshot));
    }
    if slot.in_flight {
        false
    } else {
        slot.in_flight = true;
        true
    }
}

/// Takes the newest pending snapshot for `cwd`, or clears `in_flight` when the queue is empty.
fn take_next_workspace_save(
    slots: &Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>,
    cwd: &Path,
) -> Option<(u64, ChatStorePersistSnapshot)> {
    let Ok(mut guard) = slots.lock() else {
        warn!("Workspace agent chat save lock is poisoned");
        return None;
    };
    let slot = guard.get_mut(cwd)?;
    while let Some((revision, snapshot)) = slot.pending.take() {
        if revision > slot.saved_revision {
            return Some((revision, snapshot));
        }
    }
    slot.in_flight = false;
    None
}

fn mark_workspace_saved(
    slots: &Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>,
    cwd: &Path,
    revision: u64,
) {
    let Ok(mut guard) = slots.lock() else {
        warn!("Workspace agent chat save lock is poisoned");
        return;
    };
    if let Some(slot) = guard.get_mut(cwd)
        && revision > slot.saved_revision
    {
        slot.saved_revision = revision;
    }
}

fn with_workspace_writer<T>(
    slots: &Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>,
    cwd: &Path,
    action: impl FnOnce() -> Result<T, AgentError>,
) -> Result<T, AgentError> {
    let lock_error = || std::io::Error::other("Workspace chat save lock is poisoned");
    let writer = Arc::clone(
        &slots
            .lock()
            .map_err(|_| lock_error())?
            .entry(cwd.to_path_buf())
            .or_default()
            .writer,
    );
    let _guard = writer.lock().map_err(|_| lock_error())?;
    action()
}

fn drain_workspace_saves(
    slots: &Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>,
    store_dir: &Path,
    cwd: &Path,
) -> Result<(), AgentError> {
    while let Some((revision, snapshot)) = take_next_workspace_save(slots, cwd) {
        match snapshot.save_to(store_dir, cwd) {
            Ok(()) => mark_workspace_saved(slots, cwd, revision),
            Err(err) => {
                if !retain_failed_save(slots, cwd, revision, snapshot) {
                    return Err(err);
                }
            }
        }
    }
    Ok(())
}

/// Carries failed archive changes into the next snapshot. An already queued newer snapshot can
/// retry immediately. Otherwise leave the change queued for the next save, reopen, or quit.
fn retain_failed_save(
    slots: &Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>,
    cwd: &Path,
    revision: u64,
    snapshot: ChatStorePersistSnapshot,
) -> bool {
    let Ok(mut slots) = slots.lock() else {
        return false;
    };
    let Some(slot) = slots.get_mut(cwd) else {
        return false;
    };
    if let Some((_, newer)) = &mut slot.pending {
        newer.preserve_unsaved_archive_from(snapshot);
        true
    } else {
        slot.pending = Some((revision, snapshot));
        slot.in_flight = false;
        false
    }
}

fn log_save_failure(err: &AgentError) {
    warn!(
        error = %err,
        message = %creso_ui_shared::user_error::user_message(
            creso_ui_shared::user_error::ErrorDomain::Agent,
            format!("could not save chat ({err})")
        ),
        "Failed to persist workspace agent chat store"
    );
}

fn flush_chat_snapshot_sync(
    snapshot: ChatStorePersistSnapshot,
    (store_dir, cwd): (&Path, &Path),
    revision: u64,
    slots: &Mutex<HashMap<PathBuf, WorkspaceSaveSlot>>,
) {
    if let Err(err) = with_workspace_writer(slots, cwd, || {
        enqueue_workspace_save(slots, cwd, revision, snapshot);
        drain_workspace_saves(slots, store_dir, cwd)
    }) {
        log_save_failure(&err);
    }
}

#[cfg(test)]
mod tests;
