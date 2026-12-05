//! Per-project saved tasks: lazily loaded list, the Run Task picker, and workspace wiring.
//!
//! Nothing here runs until the user opens the Run Task picker or Settings → Tasks: the tasks
//! file is read on demand on the background executor, and no watcher is started.

mod bridge;
mod picker;
mod picker_view;
mod run_state;

use std::path::{Path, PathBuf};

use creso_projects::ProjectTask;
use creso_projects::tasks::{load_tasks, save_tasks};
use gpui_kit::Context;

pub(crate) use bridge::{
    close_task_form, copy_tasks_file_path, move_task_picker_selection, on_run_task,
    open_run_task_picker, open_tasks_file, reload_project_tasks, rerun_task,
    run_command_in_terminal,
};
pub(crate) use picker::{TaskPicker, TaskPickerEvent};
pub(crate) use run_state::{TaskRun, TaskTabState, task_tab_label};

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

/// Task list of the active project, owned by the workspace as its own entity.
#[derive(Default)]
pub(crate) struct ProjectTasks {
    root: Option<PathBuf>,
    tasks: Vec<ProjectTask>,
    load: TasksLoad,
    /// Last save error, shown in the picker until the next successful change.
    save_error: Option<String>,
    /// Bumped per request so a slow load for a previous project never overwrites newer state.
    generation: u64,
}

impl ProjectTasks {
    pub(crate) fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub(crate) fn tasks(&self) -> &[ProjectTask] {
        &self.tasks
    }

    pub(crate) const fn load_state(&self) -> &TasksLoad {
        &self.load
    }

    /// `true` when the list reflects the tasks file, so it may be changed and written back.
    pub(crate) fn is_editable(&self) -> bool {
        self.root.is_some() && self.load == TasksLoad::Loaded
    }

    pub(crate) fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    /// Re-reads the tasks file of `root` in the background (also picks up hand edits).
    ///
    /// Switching to another project clears the previous project's list immediately.
    pub(crate) fn reload(&mut self, root: Option<PathBuf>, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        if self.root != root {
            self.root.clone_from(&root);
            self.tasks.clear();
            self.save_error = None;
        }
        let Some(root) = root else {
            self.load = TasksLoad::Idle;
            cx.notify();
            return;
        };
        self.load = TasksLoad::Loading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_tasks(&root) })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.generation != generation {
                    return;
                }
                match result {
                    Ok(tasks) => {
                        state.tasks = tasks;
                        state.load = TasksLoad::Loaded;
                    }
                    Err(err) => state.load = TasksLoad::Failed(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Applies `tasks` immediately and writes them to the tasks file in the background.
    ///
    /// Ignored unless the list was loaded: writing an unloaded (or unreadable) list would
    /// overwrite the tasks in the file.
    pub(crate) fn replace(&mut self, tasks: Vec<ProjectTask>, cx: &mut Context<'_, Self>) {
        if !self.is_editable() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.tasks.clone_from(&tasks);
        self.load = TasksLoad::Loaded;
        self.save_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { save_tasks(&root, &tasks) })
                .await;
            if let Err(err) = result {
                tracing::warn!(%err, "could not save project tasks");
                let _ = this.update(cx, |state, cx| {
                    if state.generation == generation {
                        state.save_error = Some(format!("Could not save tasks: {err}"));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}
