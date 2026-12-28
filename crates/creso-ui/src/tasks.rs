//! Per-project saved tasks: lazily loaded list, the Run Task picker, and workspace wiring.
//!
//! Nothing here runs until the user opens the Run Task picker or Settings → Tasks: the tasks
//! file is read on demand on the background executor, and no watcher is started.

mod bridge;
mod picker;
mod picker_view;
mod state;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use creso_kit::Context;
use creso_projects::ProjectTask;
use creso_projects::tasks::load_tasks;
use creso_ui_terminal::TaskRun;

pub(crate) use bridge::{
    close_task_form, copy_tasks_file_path, move_task_picker_selection, on_run_task,
    open_run_task_picker, open_tasks_file, reload_project_tasks, rerun_task,
    run_command_in_terminal,
};
pub(crate) use picker::{TaskPicker, TaskPickerEvent};
pub(crate) use state::TasksLoad;
use state::{ReplaceResult, TaskEffect, TasksState};

/// Task list of the active project, owned by the workspace as its own entity.
#[derive(Debug, Default)]
pub(crate) struct ProjectTasks {
    state: TasksState,
}

impl ProjectTasks {
    pub(crate) fn root(&self) -> Option<&Path> {
        self.state.root()
    }

    pub(crate) fn tasks(&self) -> &[ProjectTask] {
        self.state.tasks()
    }

    pub(crate) const fn load_state(&self) -> &TasksLoad {
        self.state.load_state()
    }

    /// `true` when the list reflects the active project's tasks file, so tasks may be run.
    pub(crate) const fn is_loaded(&self) -> bool {
        self.state.is_loaded()
    }

    /// `true` when the list reflects the tasks file, so it may be changed and written back.
    pub(crate) const fn is_editable(&self) -> bool {
        self.state.is_editable()
    }

    /// `true` while a tasks file is being read or written.
    pub(crate) fn is_working(&self) -> bool {
        self.state.is_working()
    }

    pub(crate) fn save_error(&self) -> Option<&str> {
        self.state.save_error()
    }

    /// Indices into the loaded task list that match `query`, in saved order.
    pub(crate) fn visible_indices(&self, query: &str) -> Vec<usize> {
        self.state.visible_indices(query)
    }

    /// Resolves `row` of the filtered list to a [`TaskRun`], or `None` unless the active
    /// project's tasks file is loaded.
    pub(crate) fn resolve_run(&self, query: &str, row: usize) -> Option<TaskRun> {
        self.state.resolve_run(query, row)
    }

    /// Re-reads the tasks file of `root` in the background (also picks up hand edits).
    ///
    /// Clears stale tasks immediately (including on same-root reloads) and orders the read
    /// behind any pending save for `root`.
    pub(crate) fn reload(&mut self, root: Option<PathBuf>, cx: &mut Context<'_, Self>) {
        let effect = self.state.reload(root);
        cx.notify();
        Self::dispatch(effect, cx);
    }

    /// Applies `tasks` immediately and writes them to the tasks file in the background.
    ///
    /// Ignored unless the list was loaded: writing an unloaded (or unreadable) list would
    /// overwrite the tasks in the file. Serialised per project so overlapping edits never
    /// race on disk.
    pub(crate) fn replace(&mut self, tasks: Vec<ProjectTask>, cx: &mut Context<'_, Self>) {
        let ReplaceResult::Applied(effect) = self.state.replace(tasks) else {
            return;
        };
        cx.notify();
        Self::dispatch(effect, cx);
    }

    fn dispatch(effect: Option<TaskEffect>, cx: &Context<'_, Self>) {
        let Some(effect) = effect else {
            return;
        };
        // Keep the queue alive if the workspace closes while an older save is in flight.
        // A newer reservation can supersede that write before its replacement starts.
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let mut current = effect;
            loop {
                let next = match current {
                    TaskEffect::Save {
                        root,
                        save_generation,
                        ticket,
                        tasks,
                    } => {
                        let result = cx
                            .background_executor()
                            .spawn(async move { ticket.save(&tasks) })
                            .await;
                        if let Err(err) = &result {
                            tracing::warn!(%err, "could not save project tasks");
                        }
                        let mapped = match result {
                            Ok(_) => Ok(()),
                            Err(err) => Err(err.to_string()),
                        };
                        this.update(cx, |project_tasks, cx| {
                            let (changed, next) =
                                project_tasks
                                    .state
                                    .finish_save(&root, save_generation, mapped);
                            if changed {
                                cx.notify();
                            }
                            next
                        })
                    }
                    TaskEffect::Reload {
                        root,
                        load_generation,
                    } => {
                        let load_root = root.clone();
                        let result = cx
                            .background_executor()
                            .spawn(async move { load_tasks(&load_root) })
                            .await;
                        let mapped = result.map_err(|err| err.to_string());
                        this.update(cx, |project_tasks, cx| {
                            let (changed, next) =
                                project_tasks
                                    .state
                                    .finish_reload(&root, load_generation, mapped);
                            if changed {
                                cx.notify();
                            }
                            next
                        })
                    }
                };
                let Some(op) = next else {
                    break;
                };
                current = op;
            }
        })
        .detach();
    }
}
