//! Pure state machine for per-project tasks loading, running, and serialised persistence.
//!
//! Kept free of GPUI so load guards (#394) and save/reload ordering (#393) are unit-tested
//! deterministically.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_projects::ProjectTask;
use creso_projects::tasks::{TaskWriteTicket, filter_tasks, reserve_task_save};
use creso_ui_terminal::TaskRun;

/// Loading state of the current project's task list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum TasksLoad {
    /// Nothing requested yet (or no project open).
    #[default]
    Idle,
    /// A background read is in flight.
    Loading,
    /// The list reflects the tasks file.
    Loaded,
    /// The tasks file could not be read or parsed.
    Failed(String),
}

/// Background I/O operation emitted by [`TasksState`] for a single project root.
#[derive(Debug)]
pub(super) enum TaskEffect {
    /// Persist `tasks` to disk for `root` using `ticket`.
    Save {
        root: PathBuf,
        save_generation: u64,
        ticket: TaskWriteTicket,
        tasks: Vec<ProjectTask>,
    },
    /// Read the tasks file of `root` from disk.
    Reload { root: PathBuf, load_generation: u64 },
}

/// Outcome of requesting a task-list replacement via [`TasksState::replace`].
#[derive(Debug)]
pub(super) enum ReplaceResult {
    /// Rejected because the active project's tasks file is not loaded.
    Ignored,
    /// Applied in memory; contains a background effect when no operation is already running
    /// for this project root.
    Applied(Option<TaskEffect>),
}

#[derive(Debug)]
struct PendingSave {
    save_generation: u64,
    ticket: TaskWriteTicket,
    tasks: Vec<ProjectTask>,
}

#[derive(Debug, Default)]
struct RootQueue {
    /// `true` while one background operation (save or reload) is running for this root.
    in_flight: bool,
    /// Latest unsent save for this root; always drains before any queued reload.
    pending_save: Option<PendingSave>,
    /// Generation of the latest queued reload for this root; runs after `pending_save`.
    pending_reload: Option<u64>,
}

/// State of the active project's task list plus per-project serialised I/O queues.
#[derive(Debug, Default)]
pub(super) struct TasksState {
    root: Option<PathBuf>,
    tasks: Vec<ProjectTask>,
    load: TasksLoad,
    /// Last save error for the active project, cleared on root change or next successful save.
    save_error: Option<String>,
    /// Bumped on every reload and replace so stale reload completions are ignored.
    load_generation: u64,
    /// Bumped on every replace and root change so stale save errors are ignored.
    save_generation: u64,
    /// Per-project serialised queues ensuring saves never overlap and reloads wait behind saves.
    queues: HashMap<PathBuf, RootQueue>,
}

impl TasksState {
    /// Projects without running or waiting work have no queue.
    pub(super) fn is_working(&self) -> bool {
        !self.queues.is_empty()
    }

    pub(super) fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Loaded tasks of the active project, or empty while loading, idle, or failed.
    pub(super) fn tasks(&self) -> &[ProjectTask] {
        if self.is_loaded() { &self.tasks } else { &[] }
    }

    pub(super) const fn load_state(&self) -> &TasksLoad {
        &self.load
    }

    /// `true` when the list reflects the active project's tasks file.
    pub(super) const fn is_loaded(&self) -> bool {
        self.root.is_some() && matches!(self.load, TasksLoad::Loaded)
    }

    /// `true` when the list reflects the tasks file, so it may be changed and written back.
    pub(super) const fn is_editable(&self) -> bool {
        self.is_loaded()
    }

    pub(super) fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    /// Indices into the loaded task list that match `query`, in saved order.
    ///
    /// Empty unless the active project's tasks file is loaded.
    pub(super) fn visible_indices(&self, query: &str) -> Vec<usize> {
        if !self.is_loaded() {
            return Vec::new();
        }
        filter_tasks(&self.tasks, query)
    }

    /// Resolves `row` of the filtered list to a [`TaskRun`], or `None` unless the active
    /// project's tasks file is loaded.
    pub(super) fn resolve_run(&self, query: &str, row: usize) -> Option<TaskRun> {
        if !self.is_loaded() {
            return None;
        }
        let root = self.root.as_deref()?;
        let index = filter_tasks(&self.tasks, query).get(row).copied()?;
        let task = self.tasks.get(index)?;
        Some(TaskRun::from_task(task, root))
    }

    /// Starts (or queues behind pending saves) a background reload for `root`.
    ///
    /// Clears stale tasks immediately—even on same-root reloads—so pending or failed reads
    /// never expose or run outdated commands.
    pub(super) fn reload(&mut self, root: Option<PathBuf>) -> Option<TaskEffect> {
        self.load_generation = self.load_generation.wrapping_add(1);
        let load_generation = self.load_generation;
        if self.root != root {
            self.root.clone_from(&root);
            self.save_error = None;
            self.save_generation = self.save_generation.wrapping_add(1);
        }
        self.tasks.clear();

        let Some(root) = root else {
            self.load = TasksLoad::Idle;
            return None;
        };
        self.load = TasksLoad::Loading;

        let queue = self.queues.entry(root.clone()).or_default();
        if queue.in_flight {
            queue.pending_reload = Some(load_generation);
            None
        } else {
            queue.in_flight = true;
            Some(TaskEffect::Reload {
                root,
                load_generation,
            })
        }
    }

    /// Applies `tasks` in memory and starts (or queues) a serialised background save.
    ///
    /// Ignored unless the active project's tasks file is loaded.
    pub(super) fn replace(&mut self, tasks: Vec<ProjectTask>) -> ReplaceResult {
        if !self.is_editable() {
            return ReplaceResult::Ignored;
        }
        let Some(root) = self.root.clone() else {
            return ReplaceResult::Ignored;
        };
        self.load_generation = self.load_generation.wrapping_add(1);
        self.save_generation = self.save_generation.wrapping_add(1);
        let save_generation = self.save_generation;
        self.tasks.clone_from(&tasks);
        self.load = TasksLoad::Loaded;
        self.save_error = None;

        let ticket = reserve_task_save(&root);
        let queue = self.queues.entry(root.clone()).or_default();
        queue.pending_reload = None;
        if queue.in_flight {
            queue.pending_save = Some(PendingSave {
                save_generation,
                ticket,
                tasks,
            });
            ReplaceResult::Applied(None)
        } else {
            queue.in_flight = true;
            ReplaceResult::Applied(Some(TaskEffect::Save {
                root,
                save_generation,
                ticket,
                tasks,
            }))
        }
    }

    /// Completes a background reload for `root` and returns `(ui_changed, next_effect)`.
    pub(super) fn finish_reload(
        &mut self,
        root: &Path,
        load_generation: u64,
        result: Result<Vec<ProjectTask>, String>,
    ) -> (bool, Option<TaskEffect>) {
        let next = self.finish_op(root);
        if self.load_generation != load_generation || self.root.as_deref() != Some(root) {
            return (false, next);
        }
        match result {
            Ok(tasks) => {
                self.tasks = tasks;
                self.load = TasksLoad::Loaded;
            }
            Err(err) => {
                self.tasks.clear();
                self.load = TasksLoad::Failed(err);
            }
        }
        (true, next)
    }

    /// Completes a background save for `root` and returns `(ui_changed, next_effect)`.
    pub(super) fn finish_save(
        &mut self,
        root: &Path,
        save_generation: u64,
        result: Result<(), String>,
    ) -> (bool, Option<TaskEffect>) {
        let next = self.finish_op(root);
        let is_latest_for_active_root =
            self.root.as_deref() == Some(root) && self.save_generation == save_generation;
        if !is_latest_for_active_root {
            return (false, next);
        }
        match result {
            Ok(()) => (self.save_error.take().is_some(), next),
            Err(err) => {
                self.save_error = Some(tr!("tasks.tasks.could_not_save_tasks", err));
                (true, next)
            }
        }
    }

    fn finish_op(&mut self, root: &Path) -> Option<TaskEffect> {
        let queue = self.queues.get_mut(root)?;
        if let Some(save) = queue.pending_save.take() {
            return Some(TaskEffect::Save {
                root: root.to_path_buf(),
                save_generation: save.save_generation,
                ticket: save.ticket,
                tasks: save.tasks,
            });
        }
        if let Some(load_generation) = queue.pending_reload.take()
            && self.root.as_deref() == Some(root)
            && self.load_generation == load_generation
        {
            return Some(TaskEffect::Reload {
                root: root.to_path_buf(),
                load_generation,
            });
        }
        self.queues.remove(root);
        None
    }
}
