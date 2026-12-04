use super::super::{MAX_SIDEBAR_UNDO_HISTORY, SidebarUndoOp};
use super::CresoWorkspace;
use creso_projects::{delete_entry, move_entry_exact, restore_snapshot, snapshot_entry};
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
    pub(crate) fn on_sidebar_undo(
        &mut self,
        _: &Undo,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.apply_sidebar_history(true, window, cx);
    }

    pub(crate) fn on_sidebar_redo(
        &mut self,
        _: &Redo,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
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
                Err(err) => {
                    ws.set_error(format!(
                        "{} failed: {err}",
                        if is_undo { "Undo" } else { "Redo" }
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

/// Executes the inverse of a recorded sidebar filesystem operation off the UI thread.
#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
fn execute_sidebar_history_op(
    op: SidebarUndoOp,
    root: &Path,
) -> Result<SidebarHistoryOutcome, creso_projects::ProjectError> {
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
            let mut snapshots = Vec::new();
            for path in paths.into_iter().rev() {
                if path.exists() {
                    if let Ok(Some(snap)) = snapshot_entry(&path, root) {
                        snapshots.push(snap);
                    }
                    delete_entry(&path, root)?;
                }
            }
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
