//! What a video tab shows while `FFmpeg` is not installed: one click installs it with the
//! machine's package manager, otherwise the command to run and a Retry button.
//!
//! Exists only in tabs that failed for this reason. Looking for the package manager and running
//! it happen on the background executor.

mod state;
#[cfg(test)]
mod tests;
mod view;

use std::path::PathBuf;
use std::time::Duration;

use creso_core::tool_install::InstallCancel;
use creso_kit::{Context, Global, Task};

use state::{InstallPhase, InstallState};

/// Longest an install may take before it counts as failed (`FFmpeg` brings many libraries).
const INSTALL_TIMEOUT: Duration = Duration::from_mins(30);

/// Set each time `FFmpeg` turned out to be installed: every tab that misses it starts over.
pub(super) struct FfmpegReady;

impl Global for FfmpegReady {}

/// The offer to install `FFmpeg` in one video tab.
pub(super) struct FfmpegInstall {
    /// The tab's video, for the system player.
    path: PathBuf,
    state: InstallState,
    /// The check or the install in flight (dropped with the tab).
    task: Option<Task<()>>,
    /// Stops the install in flight, also when the tab closes.
    cancel: Option<InstallCancel>,
}

impl Drop for FfmpegInstall {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}

impl FfmpegInstall {
    /// Starts looking for a package manager.
    pub(super) fn new(path: PathBuf, cx: &Context<'_, Self>) -> Self {
        let mut install = Self {
            path,
            state: InstallState::new(),
            task: None,
            cancel: None,
        };
        install.check(false, cx);
        install
    }

    /// Finds the way to install `FFmpeg`; after Retry, first whether it is there by now.
    fn check(&mut self, look_for_ffmpeg: bool, cx: &Context<'_, Self>) {
        self.task = Some(cx.spawn(async move |this, cx| {
            let option = cx
                .background_executor()
                .spawn(async move {
                    if look_for_ffmpeg && creso_media::install::is_installed() {
                        None
                    } else {
                        Some(creso_media::install::install_option())
                    }
                })
                .await;
            let _ = this.update(cx, |install, cx| {
                install.state.checked(option);
                install.changed(cx);
            });
        }));
    }

    /// Shows the new phase; with `FFmpeg` there, all tabs that miss it (this one too) start over.
    fn changed(&self, cx: &mut Context<'_, Self>) {
        if *self.state.phase() == InstallPhase::Installed {
            cx.set_global(FfmpegReady);
        }
        cx.notify();
    }

    fn retry(&mut self, cx: &mut Context<'_, Self>) {
        if self.state.retry() {
            self.check(true, cx);
            cx.notify();
        }
    }

    fn install(&mut self, cx: &mut Context<'_, Self>) {
        let Some((spec, program)) = self.state.start() else {
            return;
        };
        cx.notify();
        let cancel = InstallCancel::new();
        self.cancel = Some(cancel.clone());
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    creso_media::install::run(spec, &program, INSTALL_TIMEOUT, &cancel)
                })
                .await;
            if let Err(err) = &result {
                tracing::warn!(%err, "FFmpeg install did not finish");
            }
            let _ = this.update(cx, |install, cx| {
                install.cancel = None;
                install.state.finished(result);
                install.changed(cx);
            });
        }));
    }

    fn cancel(&mut self, cx: &mut Context<'_, Self>) {
        if self.state.cancel() {
            if let Some(cancel) = &self.cancel {
                cancel.cancel();
            }
            cx.notify();
        }
    }
}
