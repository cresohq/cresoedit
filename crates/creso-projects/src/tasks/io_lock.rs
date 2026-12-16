//! Per-project task-file serialisation and monotonic write tickets.
//!
//! Ensures concurrent reads and writes of the same `<project>/.cresoedit/tasks.toml` never
//! overlap on disk, and that a delayed earlier save can never overwrite a newer save.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use super::{ProjectTask, TaskError, tasks_file_path, write_tasks_unlocked};

#[derive(Debug)]
pub(super) struct ProjectTasksLock {
    io: Mutex<()>,
    latest_seq: AtomicU64,
}

impl ProjectTasksLock {
    const fn new() -> Self {
        Self {
            io: Mutex::new(()),
            latest_seq: AtomicU64::new(0),
        }
    }
}

fn project_locks() -> &'static Mutex<HashMap<PathBuf, Weak<ProjectTasksLock>>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Weak<ProjectTasksLock>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn lock_for(project_root: &Path) -> Arc<ProjectTasksLock> {
    let key = tasks_file_path(project_root);
    let mut map = project_locks()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
        return existing;
    }
    map.retain(|_, weak| weak.strong_count() > 0);
    let lock = Arc::new(ProjectTasksLock::new());
    map.insert(key, Arc::downgrade(&lock));
    lock
}

/// Runs `f` while holding the per-project task-file I/O lock.
pub(super) fn with_project_io_lock<T>(project_root: &Path, f: impl FnOnce() -> T) -> T {
    let lock = lock_for(project_root);
    let _guard = lock.io.lock().unwrap_or_else(PoisonError::into_inner);
    f()
}

/// Result of persisting a task list through [`TaskWriteTicket::save`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskSaveOutcome {
    /// The task list was written to disk.
    Written,
    /// A newer [`TaskWriteTicket`] was already reserved for the same project before this write
    /// ran, so the stale write was skipped without modifying disk.
    Superseded,
}

/// Ordered write reservation for one project's tasks file.
///
/// Created synchronously (without filesystem I/O) via [`reserve_task_save`] when an edit is
/// committed, then executed off the UI thread via [`TaskWriteTicket::save`]. If a newer ticket
/// is reserved before this ticket acquires the per-project lock, this write is skipped so a
/// delayed earlier save can never overwrite a newer edit.
#[derive(Debug)]
pub struct TaskWriteTicket {
    project_root: PathBuf,
    lock: Arc<ProjectTasksLock>,
    seq: u64,
}

impl TaskWriteTicket {
    /// Persists `tasks` unless a newer [`TaskWriteTicket`] has already been reserved for this
    /// project.
    ///
    /// # Errors
    ///
    /// Returns [`TaskError`] if validation, serialisation, or writing fails.
    pub fn save(self, tasks: &[ProjectTask]) -> Result<TaskSaveOutcome, TaskError> {
        self.save_with_hook(tasks, || {})
    }

    pub(super) fn save_with_hook(
        self,
        tasks: &[ProjectTask],
        before_write: impl FnOnce(),
    ) -> Result<TaskSaveOutcome, TaskError> {
        let _guard = self.lock.io.lock().unwrap_or_else(PoisonError::into_inner);
        if self.seq < self.lock.latest_seq.load(Ordering::Acquire) {
            return Ok(TaskSaveOutcome::Superseded);
        }
        before_write();
        write_tasks_unlocked(&self.project_root, tasks)?;
        Ok(TaskSaveOutcome::Written)
    }
}

/// Reserves the next write slot for `project_root` without performing filesystem I/O.
pub fn reserve_task_save(project_root: &Path) -> TaskWriteTicket {
    let lock = lock_for(project_root);
    let seq = lock
        .latest_seq
        .fetch_add(1, Ordering::AcqRel)
        .wrapping_add(1);
    TaskWriteTicket {
        project_root: project_root.to_path_buf(),
        lock,
        seq,
    }
}
