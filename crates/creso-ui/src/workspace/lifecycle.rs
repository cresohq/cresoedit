//! Window lifecycle: restore, close hooks, runtime teardown, and status notices.
//!
//! Before a window close, a quit, or a project switch drops tabs whose unsaved edits no backup
//! covers (see [`super::unsaved::plan::needs_save_decision`]), it asks Save, Discard, or Cancel in
//! one in-app dialog. Text tabs are backed up instead and never asked about. This runs only when
//! a window closes, the app quits, or the project switches.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use creso_core::{ConfigNotice, Document, DocumentId, LogLevel, WindowSession};
use creso_kit::{App, Context, Subscription, Task, WeakEntity, Window};

use super::custom_editor::workspace as custom;
use super::focus_fallback::{self, FocusTarget};
use super::launch_files::PendingRestore;
use super::unsaved::plan::{
    LeaveReason, SaveProgress, needs_save_decision, save_decision_buttons, save_decision_text,
    save_progress,
};
use super::{CresoWorkspace, StatusLevel, StatusNotice, leaving_agents};
use crate::actions::CloseWindow;
use crate::app_state;
use crate::launch::new_files;
use crate::modals::ConfirmDialog;
use crate::unsaved_backups::UnsavedBackups;
use crate::window_frame::FrameActions;

use super::documents::open_paths::{OpenKind, open_paths};
use super::session::RestoredTabs;

/// Drops the files of `restore` that cannot open (any more). Background executor only.
fn keep_openable(restore: &mut RestoredTabs, new: &HashSet<PathBuf>) {
    restore
        .files
        .retain(|path| new_files::is_openable(path, new));
    restore.active = restore
        .active
        .take()
        .filter(|path| new_files::is_openable(path, new));
}

/// A notice the first workspace window shows after launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartupNotice {
    /// Part or all of `config.toml` was not used.
    Config(ConfigNotice),
    /// The previous launch crashed.
    Crash,
    /// The previous launch closed because the connection to the display ended.
    DisplayLost,
}

impl StartupNotice {
    /// The notice to show. All are rare; settings that changed under the user win because
    /// they are what the user notices first.
    pub(crate) fn pick(
        config: Option<ConfigNotice>,
        crash: Option<String>,
        display_lost: bool,
    ) -> Option<Self> {
        if let Some(notice) = &config {
            tracing::warn!("config.toml was not read in full: {}", notice.message());
        }
        config
            .map(Self::Config)
            .or_else(|| crash.map(|_| Self::Crash))
            .or_else(|| display_lost.then_some(Self::DisplayLost))
    }
}

impl StatusNotice {
    pub(super) fn startup(notice: StartupNotice) -> Self {
        match notice {
            StartupNotice::Config(notice) => Self {
                level: StatusLevel::Config,
                message: notice.message(),
            },
            StartupNotice::Crash => Self {
                level: StatusLevel::Crash,
                message: String::from(tr!("workspace.lifecycle.cresoedit_recovered_from_a_crash")),
            },
            StartupNotice::DisplayLost => Self {
                level: StatusLevel::DisplayLost,
                message: String::from(tr!("workspace.lifecycle.the_display_connection_ended")),
            },
        }
    }
}

/// Clears `pending_project_path` and `pending_restore` when the restored project folder is
/// missing, returning the user-facing error message if this restore is still the pending one.
fn clear_missing_restored_project(
    pending_project_path: &mut Option<PathBuf>,
    pending_restore: &mut PendingRestore,
    missing: &std::path::Path,
) -> Option<String> {
    if pending_project_path.as_deref() != Some(missing) {
        return None;
    }
    *pending_project_path = None;
    pending_restore.tabs.clear();
    Some(tr!(
        "workspace.lifecycle.project_folder_not_found",
        missing = missing.display()
    ))
}

/// What the window buttons and the menu button in the upper corners do.
pub(super) fn frame_actions(workspace: WeakEntity<CresoWorkspace>) -> FrameActions {
    FrameActions {
        // The same path as File → Close Window: ask about edits no backup covers, save the
        // session, then close.
        close: Box::new(move |window, cx| {
            let close_now = workspace
                .update(cx, |workspace, cx| {
                    workspace.request_window_close(window, cx)
                })
                .unwrap_or(true);
            if close_now {
                window.remove_window();
            }
        }),
        show_menu: |position, window, cx| {
            crate::menu::compact_app_menu().show(position, window, cx);
        },
    }
}

impl CresoWorkspace {
    /// The status bar notice and whether it offers to open `config.toml`.
    #[cfg(test)]
    pub(crate) fn status_notice(&self) -> Option<(&str, bool)> {
        self.status
            .notice
            .as_ref()
            .map(|notice| (notice.message.as_str(), notice.level == StatusLevel::Config))
    }

    pub(super) fn register_window_lifecycle_hooks(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Vec<Subscription> {
        let bounds_sub = cx.observe_window_bounds(window, |this, window, cx| {
            this.sync_window_session(window, cx);
        });
        // Leaving the window (for another window or app) is a save point for caret and scroll
        // positions too.
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.sync_window_session(window, cx);
            } else {
                this.autosave_on_deactivation(window, cx);
                this.save_window_session(window, cx);
            }
        });
        // Safety net: when the focused element disappears, keep the keys flowing through the
        // workspace instead of leaving the window without shortcuts (#94).
        let focus_lost_sub = cx.on_focus_lost(window, |this, window, cx| {
            this.restore_lost_focus(window, cx);
        });
        let weak_self = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak_self.upgrade().is_none_or(|entity| {
                entity.update(cx, |ws, cx| ws.request_window_close(window, cx))
            })
        });
        vec![bounds_sub, activation_sub, focus_lost_sub]
    }

    /// Moves the focus to `target`. [`FocusTarget::Ancestor`] falls back to the workspace when
    /// GPUI is not dispatching a focus loss.
    pub(crate) fn move_focus(
        &self,
        target: FocusTarget,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match target {
            FocusTarget::Keep => {}
            FocusTarget::ActiveEditor => self.focus_active_editor(window, cx),
            FocusTarget::Ancestor => match window.focus_lost_restore_target(cx) {
                Some(handle) => handle.focus(window, cx),
                None => self.focus_handle.focus(window, cx),
            },
            FocusTarget::Workspace => self.focus_handle.focus(window, cx),
        }
    }

    /// Safety net for a window whose focused element is gone: keeps the keys flowing through the
    /// workspace. Called by GPUI only when the focus is lost, so it costs nothing otherwise.
    fn restore_lost_focus(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let has_ancestor = window.focus_lost_restore_target(cx).is_some();
        let target = focus_fallback::after_focus_lost(has_ancestor);
        tracing::debug!(?target, "focused element disappeared; restoring focus");
        self.move_focus(target, window, cx);
    }

    /// Opens the project and tabs of the window's last session in the background. Returns the
    /// project and the tabs still opening; launch files wait for them.
    pub(super) fn schedule_initial_restore(
        initial_session: Option<&WindowSession>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> (Option<PathBuf>, PendingRestore) {
        let restored_project = initial_session.and_then(|session| session.project_path.clone());
        let restored = initial_session.map_or_default(|session| RestoredTabs {
            files: session.open_files.clone(),
            active: session.active_file.clone(),
            editor: session.editor.clone(),
        });
        // A launch may ask for files that do not exist yet; they open as empty tabs.
        let new = new_files::among(&restored.files, cx);

        if let Some(project_root) = restored_project.clone() {
            let mut restore = restored.clone();
            cx.spawn_in(window, async move |this, cx| {
                let (project_ok, restore) = cx
                    .background_executor()
                    .spawn(
                        #[expect(
                            clippy::disallowed_methods,
                            reason = "runs on the background executor"
                        )]
                        async move {
                            // A remote project comes back through the connect dialog.
                            let project_ok =
                                creso_ssh::is_remote(&project_root) || project_root.is_dir();
                            keep_openable(&mut restore, &new);
                            let project = if project_ok {
                                Ok(project_root)
                            } else {
                                Err(project_root)
                            };
                            (project, restore)
                        },
                    )
                    .await;
                let _ = this.update_in(cx, |ws, window, cx| match project_ok {
                    Ok(root) => ws.open_project_with_restore_async(&root, restore, window, cx),
                    Err(missing) => ws.handle_missing_restored_project(&missing, window, cx),
                });
            })
            .detach();
        } else {
            // A window without a project brings back the unsaved tabs of closed windows without
            // one (a project's come back when it opens).
            let unsaved = UnsavedBackups::adopt(None, cx);
            if restored.is_empty() && unsaved.is_none() {
                return (restored_project, PendingRestore::new(restored, false));
            }
            let mut restore = restored.clone();
            cx.spawn_in(window, async move |this, cx| {
                let restore = cx
                    .background_executor()
                    .spawn(async move {
                        keep_openable(&mut restore, &new);
                        restore
                    })
                    .await;
                let _ = this.update_in(cx, |ws, window, cx| {
                    if restore.is_empty() && unsaved.is_none() {
                        ws.finish_session_restore(window, cx);
                    } else {
                        let project = ws.explorer.root_path().map(Path::to_path_buf);
                        open_paths(restore, OpenKind::Session, unsaved, project, window, cx);
                    }
                });
            })
            .detach();
        }

        (restored_project, PendingRestore::new(restored, true))
    }

    /// Clears the pending restore when a saved project folder no longer exists, switches to the
    /// overview, and tells the user which folder is missing.
    pub(super) fn handle_missing_restored_project(
        &mut self,
        missing: &std::path::Path,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(message) = clear_missing_restored_project(
            &mut self.pending_project_path,
            &mut self.pending_restore,
            missing,
        ) {
            self.set_overview_open(true, cx);
            self.set_error(message);
            self.finish_session_restore(window, cx);
            self.sync_window_session(window, cx);
            cx.notify();
        } else {
            self.finish_session_restore(window, cx);
        }
    }

    pub(crate) fn prepare_for_window_close(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.release_unsaved(cx);
        self.shutdown_runtime_resources(cx);
        self.save_active_project_session(cx);
        let snapshot = self.snapshot_window_session(window, cx);
        app_state::record_window_closing(self.window_id, snapshot, cx);
    }

    /// Detaches this window's agents and stops the project watcher and PTY sessions so no
    /// window-local child processes outlive the window.
    pub(crate) fn shutdown_runtime_resources(&mut self, cx: &mut Context<'_, Self>) {
        self.with_chat(cx, |chat, cx| chat.detach_workspace_agents(cx));
        self.explorer.watcher = None;
        drop(self.explorer.watcher_task.take());
        drop(self.explorer.projectless_probe_task.take());
        self.explorer.history_recording = None;
        let overview = self.navigation.overview.clone();
        overview.update(cx, crate::overview::Overview::close);
        self.terminal.update(cx, |term, _| term.shutdown());
        self.terminal_open = false;
    }

    pub(crate) fn set_info(&mut self, message: impl Into<String>) {
        self.status.notice = Some(StatusNotice {
            level: StatusLevel::Info,
            message: message.into(),
        });
        self.status.notice_held_until = None;
    }

    /// Removes an informational notice (such as the progress of a Git operation that failed),
    /// keeping errors and launch notices.
    pub(crate) fn clear_info_notice(&mut self) {
        if self
            .status
            .notice
            .as_ref()
            .is_some_and(|notice| notice.level == StatusLevel::Info)
        {
            self.status.notice = None;
            self.status.notice_held_until = None;
        }
    }

    /// Like [`Self::set_info`], and kept over the format and save messages that follow within a
    /// few seconds ([`Self::set_format_info`]), so a notice about the work it starts is seen.
    pub(crate) fn set_held_info(&mut self, message: impl Into<String>) {
        self.set_info(message);
        self.status.notice_held_until = super::status_bar::hold::held_until(Instant::now());
    }

    /// Like [`Self::set_info`] for the result of a format or save, which does not replace a
    /// notice from [`Self::set_held_info`] while it is held.
    pub(crate) fn set_format_info(&mut self, message: impl Into<String>) {
        if !super::status_bar::hold::is_held(self.status.notice_held_until, Instant::now()) {
            self.set_info(message);
        }
    }

    /// Like [`Self::set_info`] for messages the user did not ask for (a restored project), which
    /// must not hide a launch notice about `config.toml`, a crash, or a lost display before it
    /// was seen.
    pub(crate) fn set_routine_info(&mut self, message: impl Into<String>) {
        let launch_notice = self.status.notice.as_ref().is_some_and(|notice| {
            matches!(
                notice.level,
                StatusLevel::Config | StatusLevel::Crash | StatusLevel::DisplayLost
            )
        });
        if !launch_notice {
            self.set_info(message);
        }
    }

    pub(crate) fn set_error(&mut self, message: impl Into<String>) {
        self.status.notice = Some(StatusNotice {
            level: StatusLevel::Error,
            message: message.into(),
        });
        self.status.notice_held_until = None;
    }

    /// Removes the error `message` when it is no longer true. Another message stays.
    pub(super) fn take_back_error(&mut self, message: &str) {
        let shown = self.status.notice.as_ref();
        if shown
            .is_some_and(|notice| notice.level == StatusLevel::Error && notice.message == message)
        {
            self.status.notice = None;
            self.status.notice_held_until = None;
        }
    }

    /// Logs and surfaces a domain error through the status bar (never silent).
    pub(crate) fn report_error(
        &mut self,
        domain: crate::user_error::ErrorDomain,
        detail: impl std::fmt::Display,
    ) {
        let message = crate::user_error::user_message(domain, detail);
        tracing::error!(%message, ?domain, "user-visible error");
        self.set_error(message);
    }

    pub(crate) fn set_log_level(&mut self, level: LogLevel, cx: &mut Context<'_, Self>) {
        if self.config.log_level == level {
            return;
        }
        self.config.log_level = level;
        self.persist_config_with_info(
            tr!(
                "workspace.lifecycle.log_level_set_to_restart_cresoedit",
                level = creso_i18n::library_text(level.display_name())
            ),
            cx,
        );
    }
}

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
            self.set_info(tr!(
                "workspace.lifecycle.answer_the_open_dialog_about_unsaved"
            ));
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
        let (save, discard) = save_decision_buttons(reason);
        let answer = ConfirmDialog::new("save-before-leaving", title)
            .detail(detail)
            .secondary(tr!("common.cancel"))
            .danger(discard)
            .primary(save)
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
                            ws.set_error(tr!(
                                "workspace.lifecycle.saving_took_too_long_nothing_was"
                            ));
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
    /// tabs no backup covers, and before the app ends about agents that go on. The window closes
    /// itself after the answers.
    pub(crate) fn request_window_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let ids = self.tabs_needing_save_decision(cx);
        let leaves_agents = app_state::closing_leaves_agents(cx);
        if (ids.is_empty() && !leaves_agents) || app_state::quit_in_progress(cx) {
            self.prepare_for_window_close(window, cx);
            return true;
        }
        let decision = self.confirm_leaving_unsaved(LeaveReason::CloseWindow, ids, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let mut closes = decision.await;
            if closes {
                // An agent may have begun or ended while the other dialog was open.
                let agents = this.update_in(cx, |ws, window, cx| {
                    let asks = app_state::closing_leaves_agents(cx);
                    asks.then(|| leaving_agents::confirm(ws, window, cx))
                });
                closes = match agents {
                    Ok(Some(agents)) => agents.await,
                    Ok(None) => true,
                    Err(_) => return,
                };
            }
            if closes {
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

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{StartupNotice, clear_missing_restored_project};
    use crate::workspace::launch_files::PendingRestore;
    use crate::workspace::session::RestoredTabs;

    #[test]
    fn a_crash_is_told_before_a_lost_display() {
        let crash = || Some(String::from("report"));
        assert_eq!(StartupNotice::pick(None, None, false), None);
        assert_eq!(
            StartupNotice::pick(None, None, true),
            Some(StartupNotice::DisplayLost)
        );
        assert_eq!(
            StartupNotice::pick(None, crash(), true),
            Some(StartupNotice::Crash)
        );
    }

    #[test]
    fn missing_restored_project_clears_pending_state_and_names_folder() {
        let missing = PathBuf::from("/volumes/offline/project");
        let mut pending_project = Some(missing.clone());
        let mut pending_restore = PendingRestore::new(
            RestoredTabs::plain(
                vec![missing.join("src/main.rs")],
                Some(missing.join("src/main.rs")),
            ),
            true,
        );

        let error =
            clear_missing_restored_project(&mut pending_project, &mut pending_restore, &missing);
        assert_eq!(
            error.as_deref(),
            Some("Project folder not found: /volumes/offline/project")
        );
        assert!(pending_project.is_none());
        assert!(pending_restore.tabs.is_empty());
    }

    #[test]
    fn missing_restored_project_ignored_after_another_project_took_over() {
        let mut pending_project = Some(PathBuf::from("/projects/other"));
        let mut pending_restore = PendingRestore::new(
            RestoredTabs::plain(vec![PathBuf::from("/projects/other/a.rs")], None),
            true,
        );

        let error = clear_missing_restored_project(
            &mut pending_project,
            &mut pending_restore,
            Path::new("/volumes/offline/project"),
        );
        assert!(error.is_none());
        assert_eq!(pending_project, Some(PathBuf::from("/projects/other")));
        assert!(!pending_restore.tabs.is_empty());
    }
}
