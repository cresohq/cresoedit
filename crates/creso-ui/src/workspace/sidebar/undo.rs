use super::super::{MAX_SIDEBAR_UNDO_HISTORY, SidebarUndoOp};
use super::CresoWorkspace;
use creso_projects::{
    ProjectError, SnapshotLimit, delete_entries_with_snapshots, move_entry_exact, restore_snapshot,
};
use gpui_kit::component::input::{Redo, Undo};
use gpui_kit::{Context, Window};
use std::path::{Path, PathBuf};

impl CresoWorkspace {
    pub(in crate::workspace) fn push_sidebar_undo(&mut self, op: SidebarUndoOp) {
        self.explorer.undo_stack.push(op);
        if self.explorer.undo_stack.len() > MAX_SIDEBAR_UNDO_HISTORY {
            self.explorer.undo_stack.remove(0);
        }
        self.explorer.redo_stack.clear();
    }

    /// Copies Finder / external drops into `target_dir` inside the open project.
    pub(crate) fn on_sidebar_undo(&mut self, _: &Undo, window: &Window, cx: &Context<'_, Self>) {
        self.apply_sidebar_history(true, window, cx);
    }

    pub(crate) fn on_sidebar_redo(&mut self, _: &Redo, window: &Window, cx: &Context<'_, Self>) {
        self.apply_sidebar_history(false, window, cx);
    }

    fn apply_sidebar_history(&mut self, is_undo: bool, window: &Window, cx: &Context<'_, Self>) {
        let Some(root) = self.explorer.tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };
        let op = if is_undo {
            self.explorer.undo_stack.pop()
        } else {
            self.explorer.redo_stack.pop()
        };
        let Some(op) = op else {
            return;
        };

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { execute_sidebar_history_op(op, &root) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok(outcome) => {
                    for (from, to) in outcome.rebinds {
                        ws.rebind_renamed_documents(&from, &to, window, cx);
                    }
                    if is_undo {
                        ws.explorer.redo_stack.push(outcome.inverse);
                    } else {
                        ws.explorer.undo_stack.push(outcome.inverse);
                    }
                    ws.refresh_active_project(window, cx);
                    ws.update_window_title(window, cx);
                    ws.set_info(if is_undo {
                        format!("Undid {}", outcome.message)
                    } else {
                        format!("Redid {}", outcome.message)
                    });
                    cx.notify();
                }
                Err(failure) => {
                    // The disk was left (or put back) as it was: keep the step to try again.
                    if let Some(op) = failure.retry {
                        if is_undo {
                            ws.explorer.undo_stack.push(op);
                        } else {
                            ws.explorer.redo_stack.push(op);
                        }
                    }
                    ws.set_error(format!(
                        "{} failed: {}",
                        if is_undo { "Undo" } else { "Redo" },
                        failure.error
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

struct SidebarHistoryOutcome {
    inverse: SidebarUndoOp,
    rebinds: Vec<(PathBuf, PathBuf)>,
    message: String,
}

/// A failed history step, with the step itself when the disk was left unchanged.
struct SidebarHistoryFailure {
    error: ProjectError,
    retry: Option<SidebarUndoOp>,
}

impl From<ProjectError> for Box<SidebarHistoryFailure> {
    fn from(error: ProjectError) -> Self {
        Self::new(SidebarHistoryFailure { error, retry: None })
    }
}

/// Executes the inverse of a recorded sidebar filesystem operation off the UI thread.
fn execute_sidebar_history_op(
    op: SidebarUndoOp,
    root: &Path,
) -> Result<SidebarHistoryOutcome, Box<SidebarHistoryFailure>> {
    match op {
        SidebarUndoOp::Moved(pairs) => {
            let mut rebinds = Vec::new();
            let mut inverse_pairs = Vec::new();
            for (old_path, new_path) in pairs.into_iter().rev() {
                move_entry_exact(&new_path, &old_path, root)?;
                rebinds.push((new_path.clone(), old_path.clone()));
                inverse_pairs.push((new_path, old_path));
            }
            inverse_pairs.reverse();
            let message = if rebinds.len() == 1 {
                String::from("move/rename")
            } else {
                format!("move of {} items", rebinds.len())
            };
            Ok(SidebarHistoryOutcome {
                inverse: SidebarUndoOp::Moved(inverse_pairs),
                rebinds,
                message,
            })
        }
        SidebarUndoOp::Created(paths) => {
            // Captures every entry before removing any, so nothing is lost without a Redo.
            let snapshots = match delete_entries_with_snapshots(&paths, root) {
                Ok(snapshots) => snapshots,
                Err(error) => {
                    // A remote step can never succeed: drop it so older steps stay reachable.
                    let retry = (!matches!(
                        error,
                        ProjectError::SnapshotUnavailable {
                            reason: SnapshotLimit::RemoteProject,
                            ..
                        }
                    ))
                    .then_some(SidebarUndoOp::Created(paths));
                    return Err(Box::new(SidebarHistoryFailure { error, retry }));
                }
            };
            let message = if snapshots.len() == 1 {
                String::from("creation")
            } else {
                format!("creation of {} items", snapshots.len())
            };
            Ok(SidebarHistoryOutcome {
                inverse: SidebarUndoOp::Deleted(snapshots),
                rebinds: Vec::new(),
                message,
            })
        }
        SidebarUndoOp::Deleted(snapshots) => {
            let mut restored_paths = Vec::new();
            for snap in snapshots.into_iter().rev() {
                let target = snap.path().to_path_buf();
                restore_snapshot(&snap, root)?;
                restored_paths.push(target);
            }
            let message = if restored_paths.len() == 1 {
                String::from("deletion")
            } else {
                format!("deletion of {} items", restored_paths.len())
            };
            Ok(SidebarHistoryOutcome {
                inverse: SidebarUndoOp::Created(restored_paths),
                rebinds: Vec::new(),
                message,
            })
        }
    }
}
