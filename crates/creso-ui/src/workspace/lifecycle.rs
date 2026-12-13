//! Window lifecycle: restore, close hooks, runtime teardown, and status notices.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use creso_core::{ConfigNotice, LogLevel, WindowSession};
use gpui_kit::{Context, Subscription, Window};

use super::focus_fallback::{self, FocusTarget};
use super::launch_files::PendingRestore;
use super::{CresoWorkspace, StatusLevel, StatusNotice};
use crate::app_state;
use crate::launch::new_files;
use crate::unsaved_backups::UnsavedBackups;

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
}

impl StartupNotice {
    /// The notice to show. Both are rare; settings that changed under the user win because
    /// they are what the user notices first.
    pub(crate) fn pick(config: Option<ConfigNotice>, crash: Option<String>) -> Option<Self> {
        if let Some(notice) = &config {
            tracing::warn!("config.toml was not read in full: {}", notice.message());
        }
        config
            .map(Self::Config)
            .or_else(|| crash.map(|_| Self::Crash))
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
                message: String::from("CresoEdit recovered from a crash."),
            },
        }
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
            if let Some(entity) = weak_self.upgrade() {
                entity.update(cx, |ws, cx| {
                    ws.prepare_for_window_close(window, cx);
                });
            }
            true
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
                            (project_ok.then_some(project_root), restore)
                        },
                    )
                    .await;
                let _ = this.update_in(cx, |ws, window, cx| match project_ok {
                    Some(root) => ws.open_project_with_restore_async(&root, restore, window, cx),
                    None => ws.finish_session_restore(window, cx),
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
                        open_paths(restore, OpenKind::Session, unsaved, window, cx);
                    }
                });
            })
            .detach();
        }

        (restored_project, PendingRestore::new(restored, true))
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
        self.detach_workspace_agents(cx);
        self.explorer.watcher = None;
        drop(self.explorer.watcher_task.take());
        drop(self.explorer.projectless_probe_task.take());
        self.explorer.history_recording = None;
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
    /// must not hide a launch notice about `config.toml` or a crash before it was seen.
    pub(crate) fn set_routine_info(&mut self, message: impl Into<String>) {
        let launch_notice =
            self.status.notice.as_ref().is_some_and(|notice| {
                matches!(notice.level, StatusLevel::Config | StatusLevel::Crash)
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
        self.persist_config_async(cx);
        self.set_info(format!(
            "Log level set to {}. Restart CresoEdit to apply.",
            level.display_name()
        ));
        cx.notify();
    }
}
