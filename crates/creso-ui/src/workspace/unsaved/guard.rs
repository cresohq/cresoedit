//! Asks before a window close, a quit, or a project switch drops tabs whose unsaved edits no
//! backup covers (see [`super::plan::needs_save_decision`]): Save, Discard, or Cancel in one
//! in-app dialog. Text tabs are backed up instead and never asked about.
//!
//! Free when unused: it runs only when a window closes, the app quits, or the project switches.

use std::path::Path;
use std::time::Duration;

use creso_core::{Document, DocumentId};
use gpui_kit::{App, Context, Task, Window};

use super::plan::{
    LeaveReason, SaveProgress, needs_save_decision, save_decision_text, save_progress,
};
use crate::actions::CloseWindow;
use crate::modals::ConfirmDialog;
use crate::workspace::CresoWorkspace;
use crate::workspace::custom_editor::workspace as custom;
use crate::workspace::session::RestoredTabs;

/// How often a Save answered in the dialog checks whether its saves are done.
const SAVE_POLL: Duration = Duration::from_millis(50);
/// How many checks a Save waits at most (30 seconds) before it counts as failed.
const MAX_SAVE_POLLS: u32 = 600;

/// Index of the Discard button (Cancel is `0`).
const DISCARD: usize = 1;
/// Index of the Save button.
const SAVE: usize = 2;

impl CresoWorkspace {
    /// The tabs whose unsaved edits a close, quit, or switch would lose: dirty, and not covered
    /// by a backup. Takes every editor's latest text first.
    pub(crate) fn tabs_needing_save_decision(&mut self, cx: &App) -> Vec<DocumentId> {
        self.sync_editors_for_backup(cx);
        self.tabs
            .documents()
            .iter()
            .filter(|doc| needs_save_decision(doc.is_dirty(), self.tab_content(doc)))
            .map(Document::id)
            .collect()
    }

    /// Asks whether to save the `ids` tabs before `reason`. Resolves to `true` when the close,
    /// quit, or switch may go on: nothing to ask, Discard, or every save succeeded. Cancel, a
    /// dismissed dialog, a failed save, or a dialog already open resolve to `false`.
    pub(crate) fn confirm_leaving_unsaved(
        &mut self,
        reason: LeaveReason,
        ids: Vec<DocumentId>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Task<bool> {
        if ids.is_empty() {
            return Task::ready(true);
        }
        if self.unsaved.asking {
            // Answer the open dialog first: show it instead of doing nothing.
            window.activate_window();
            self.set_info("Answer the open dialog about unsaved changes first.");
            cx.notify();
            return Task::ready(false);
        }
        self.unsaved.asking = true;
        let names: Vec<String> = ids
            .iter()
            .filter_map(|id| self.tabs.document(*id))
            .map(Document::display_name)
            .collect();
        let (title, detail) = save_decision_text(reason, &names);
        let answer = ConfirmDialog::new("save-before-leaving", title)
            .detail(detail)
            .secondary("Cancel")
            .danger("Discard")
            .primary("Save")
            .open(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let proceed = match answer.await {
                Some(DISCARD) => true,
                Some(SAVE) => {
                    let started = this.update_in(cx, |ws, window, cx| {
                        for id in &ids {
                            ws.save_document_explicit(*id, false, window, cx);
                        }
                    });
                    let mut polls = 0;
                    let mut progress = if started.is_ok() {
                        SaveProgress::Wait
                    } else {
                        SaveProgress::Failed
                    };
                    while progress == SaveProgress::Wait {
                        cx.background_executor().timer(SAVE_POLL).await;
                        polls += 1;
                        progress = this
                            .update(cx, |ws, cx| {
                                ws.save_progress_of(&ids, polls >= MAX_SAVE_POLLS, cx)
                            })
                            .unwrap_or(SaveProgress::Failed);
                    }
                    if progress == SaveProgress::Failed && polls >= MAX_SAVE_POLLS {
                        let _ = this.update(cx, |ws, cx| {
                            ws.set_error("Saving took too long. Nothing was closed.");
                            cx.notify();
                        });
                    }
                    progress == SaveProgress::Saved
                }
                _ => false,
            };
            let _ = this.update(cx, |ws, _| ws.unsaved.asking = false);
            proceed
        })
    }

    /// Whether this window's Save or Discard dialog is open.
    pub(crate) const fn is_asking_to_leave(&self) -> bool {
        self.unsaved.asking
    }

    /// Where the saves of `ids` stand. A save that failed has already shown its error.
    fn save_progress_of(&self, ids: &[DocumentId], timed_out: bool, cx: &App) -> SaveProgress {
        let any_dirty = ids
            .iter()
            .filter_map(|id| self.tabs.document(*id))
            .any(Document::is_dirty);
        let busy = ids
            .iter()
            .any(|id| self.saves.running.contains(id) || custom::is_busy(self, *id, cx));
        save_progress(any_dirty, busy, timed_out)
    }

    /// The window is asked to close (File → Close Window, the title bar, the system's close
    /// button). `true`: it may close now and is ready to. `false`: a dialog asks first about
    /// tabs no backup covers, and the window closes itself after Save or Discard.
    pub(crate) fn request_window_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let ids = self.tabs_needing_save_decision(cx);
        if ids.is_empty() || crate::app_state::quit_in_progress(cx) {
            self.prepare_for_window_close(window, cx);
            return true;
        }
        let decision = self.confirm_leaving_unsaved(LeaveReason::CloseWindow, ids, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if decision.await {
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.prepare_for_window_close(window, cx);
                    window.remove_window();
                });
            }
        })
        .detach();
        false
    }

    /// File → Close Window.
    pub(in crate::workspace) fn on_close_window(
        &mut self,
        _: &CloseWindow,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.request_window_close(window, cx) {
            window.remove_window();
        }
    }

    /// Before the window switches to the project `dir`: `Some(restore)` to go on now, `None`
    /// when a dialog asks about tabs no backup covers first. After Save or Discard the switch
    /// starts again with `restore`; Cancel keeps the current project.
    pub(in crate::workspace) fn ask_before_project_switch(
        &mut self,
        dir: &Path,
        restore: RestoredTabs,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> Option<RestoredTabs> {
        // Reopening the same project keeps its tabs; the answer was given already.
        let confirmed = std::mem::take(&mut self.unsaved.leave_confirmed);
        if confirmed || self.explorer.root_path() == Some(dir) {
            return Some(restore);
        }
        let ids = self.tabs_needing_save_decision(cx);
        if ids.is_empty() {
            return Some(restore);
        }
        let dir = dir.to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(decision) = this.update_in(cx, |ws, window, cx| {
                ws.confirm_leaving_unsaved(LeaveReason::SwitchProject, ids, window, cx)
            }) else {
                return;
            };
            if decision.await {
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.unsaved.leave_confirmed = true;
                    ws.open_project_with_restore_async(&dir, restore, window, cx);
                    ws.unsaved.leave_confirmed = false;
                });
            }
        })
        .detach();
        None
    }
}
