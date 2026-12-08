//! Window lifecycle: restore, close hooks, runtime teardown, and status notices.

use std::path::PathBuf;

use creso_core::{ConfigNotice, LogLevel, WindowSession};
use gpui_kit::{Context, Subscription, Window};

use super::focus_fallback::{self, FocusTarget};
use super::{CresoWorkspace, StatusLevel, StatusNotice};
use crate::app_state;
use crate::launch::new_files;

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
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.sync_window_session(window, cx);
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

    pub(super) fn schedule_initial_restore(
        initial_session: Option<&WindowSession>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> (Option<PathBuf>, Vec<PathBuf>, Option<PathBuf>) {
        let restored_project = initial_session.and_then(|session| session.project_path.clone());
        let restored_files: Vec<PathBuf> =
            initial_session.map_or_default(|session| session.open_files.clone());
        let restored_active = initial_session.and_then(|session| session.active_file.clone());
        // A launch may ask for files that do not exist yet; they open as empty tabs.
        let new = new_files::among(&restored_files, cx);

        if let Some(project_root) = restored_project.clone() {
            let files = restored_files.clone();
            let active = restored_active.clone();
            cx.spawn_in(window, async move |this, cx| {
                let (project_ok, files, active) = cx
                    .background_executor()
                    .spawn(
                        #[expect(
                            clippy::disallowed_methods,
                            reason = "runs on the background executor"
                        )]
                        async move {
                            let project_ok = project_root.is_dir();
                            let files: Vec<PathBuf> = files
                                .into_iter()
                                .filter(|path| new_files::is_openable(path, &new))
                                .collect();
                            let active = active.filter(|path| new_files::is_openable(path, &new));
                            (project_ok.then_some(project_root), files, active)
                        },
                    )
                    .await;
                let Some(project_root) = project_ok else {
                    return;
                };
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.open_project_with_restore_async(&project_root, files, active, window, cx);
                });
            })
            .detach();
        } else if !restored_files.is_empty() {
            let files = restored_files.clone();
            let active = restored_active.clone();
            cx.spawn_in(window, async move |this, cx| {
                let (files, active) = cx
                    .background_executor()
                    .spawn(async move {
                        let files: Vec<PathBuf> = files
                            .into_iter()
                            .filter(|path| new_files::is_openable(path, &new))
                            .collect();
                        let active = active.filter(|path| new_files::is_openable(path, &new));
                        (files, active)
                    })
                    .await;
                if files.is_empty() {
                    return;
                }
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.open_paths_with_active_async(files, active, true, window, cx);
                });
            })
            .detach();
        }

        (restored_project, restored_files, restored_active)
    }

    pub(crate) fn prepare_for_window_close(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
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
        self.explorer.history_recording = None;
        self.terminal.update(cx, |term, _| term.shutdown());
        self.terminal_open = false;
    }

    pub(crate) fn set_info(&mut self, message: impl Into<String>) {
        self.status.notice = Some(StatusNotice {
            level: StatusLevel::Info,
            message: message.into(),
        });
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
