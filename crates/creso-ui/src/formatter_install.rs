//! Modal that offers to install a formatter that is not installed.
//!
//! Opened by Format Document and Format on save when the formatter is missing. Nothing here exists
//! until a format fails: finding the installer and installing run on the background executor.

mod view;

use std::path::PathBuf;
use std::time::Duration;

use creso_core::formatter::install::install_spec;
use creso_core::tool_install::{
    InstallCancel, InstallError, InstallSpec, find_program, run_install,
};
use creso_kit::{Context, EventEmitter, FocusHandle, Focusable, Task};

/// Longest an install may take before it counts as failed.
const INSTALL_TIMEOUT: Duration = Duration::from_mins(10);

/// Requests from the modal to the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatterInstallEvent {
    /// Close the modal without formatting.
    Cancel,
    /// The tool is installed now: close the modal and format the document.
    Installed,
    /// The running install was stopped: close the modal and say so.
    InstallCancelled,
}

/// Where the modal stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InstallPhase {
    /// Looking for the installer (Homebrew, rustup).
    Checking,
    /// The installer is there: offer the Install button.
    Ready,
    /// No installer: show the command to copy and the tool's install page.
    Manual,
    /// The install is running.
    Installing,
    /// Cancel was pressed during the install: the installer is being stopped.
    Cancelling,
    /// The install failed with this (shortened) output; the button offers to try again.
    Failed(String),
    /// The tool is installed; the modal is closing.
    Installed,
}

/// What the modal asks about.
pub(crate) struct InstallRequest {
    /// The missing formatter executable.
    pub(crate) tool: &'static str,
    /// Display name of the document's language.
    pub(crate) language: &'static str,
    /// Whether "Don't show again" is offered (Format on save only).
    pub(crate) offer_dismiss: bool,
    /// Folder the installer runs in (the document's folder or the project root), so rustup adds
    /// rustfmt to the project's pinned toolchain.
    pub(crate) directory: Option<PathBuf>,
}

/// State of the missing-formatter modal.
pub(crate) struct FormatterInstall {
    tool: &'static str,
    language: &'static str,
    directory: Option<PathBuf>,
    spec: Option<&'static InstallSpec>,
    installer: Option<PathBuf>,
    phase: InstallPhase,
    /// Whether "Don't show again" is offered (Format on save only).
    offer_dismiss: bool,
    dont_show_again: bool,
    focus_handle: FocusHandle,
    /// The installer lookup or the install in flight (dropped with the modal).
    task: Option<Task<()>>,
    /// Stops the install in flight; cancelled when the modal closes, so no install outlives it.
    cancel: Option<InstallCancel>,
}

impl Drop for FormatterInstall {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}

impl EventEmitter<FormatterInstallEvent> for FormatterInstall {}

impl Focusable for FormatterInstall {
    fn focus_handle(&self, _cx: &creso_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FormatterInstall {
    /// Opens the modal for `request` and starts looking for the tool's installer.
    pub(crate) fn new(request: InstallRequest, cx: &Context<'_, Self>) -> Self {
        let spec = install_spec(request.tool);
        let mut modal = Self {
            tool: request.tool,
            language: request.language,
            directory: request.directory,
            spec,
            installer: None,
            phase: InstallPhase::Manual,
            offer_dismiss: request.offer_dismiss,
            dont_show_again: false,
            focus_handle: cx.focus_handle(),
            task: None,
            cancel: None,
        };
        if let Some(spec) = spec {
            modal.phase = InstallPhase::Checking;
            let program = spec.installer.program();
            modal.task = Some(cx.spawn(async move |this, cx| {
                let installer = cx
                    .background_executor()
                    .spawn(async move { find_program(program) })
                    .await;
                let _ = this.update(cx, |modal, cx| {
                    modal.phase = if installer.is_some() {
                        InstallPhase::Ready
                    } else {
                        InstallPhase::Manual
                    };
                    modal.installer = installer;
                    cx.notify();
                });
            }));
        }
        modal
    }

    /// The missing formatter executable.
    pub(crate) const fn tool(&self) -> &'static str {
        self.tool
    }

    /// Whether the user checked "Don't show again" (and did not install the tool after all).
    pub(crate) fn dont_show_again(&self) -> bool {
        self.offer_dismiss && self.dont_show_again && self.phase != InstallPhase::Installed
    }

    /// Whether an install runs (or is being stopped): closing the modal must cancel it first.
    pub(crate) const fn is_installing(&self) -> bool {
        matches!(
            self.phase,
            InstallPhase::Installing | InstallPhase::Cancelling
        )
    }

    /// Cancel: closes the modal, or first stops the running install. The modal closes once the
    /// installer has exited, so another install does not find it busy.
    pub(crate) fn cancel(&mut self, cx: &mut Context<'_, Self>) {
        match self.phase {
            InstallPhase::Installing => {
                if let Some(cancel) = &self.cancel {
                    cancel.cancel();
                }
                self.phase = InstallPhase::Cancelling;
                cx.notify();
            }
            InstallPhase::Cancelling => {}
            _ => cx.emit(FormatterInstallEvent::Cancel),
        }
    }

    /// Runs the install in the background; on success the workspace formats the document.
    fn install(&mut self, cx: &mut Context<'_, Self>) {
        let (Some(spec), Some(installer)) = (self.spec, self.installer.clone()) else {
            return;
        };
        if !matches!(self.phase, InstallPhase::Ready | InstallPhase::Failed(_)) {
            return;
        }
        self.phase = InstallPhase::Installing;
        cx.notify();
        let directory = self.directory.clone();
        let cancel = InstallCancel::new();
        self.cancel = Some(cancel.clone());
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    run_install(
                        spec,
                        &installer,
                        directory.as_deref(),
                        INSTALL_TIMEOUT,
                        &cancel,
                    )
                })
                .await;
            let _ = this.update(cx, |modal, cx| match result {
                Ok(()) => {
                    modal.phase = InstallPhase::Installed;
                    cx.emit(FormatterInstallEvent::Installed);
                }
                // Also when the installer failed on its own right after Cancel was pressed.
                Err(ref err)
                    if matches!(err, InstallError::Cancelled)
                        || modal.phase == InstallPhase::Cancelling =>
                {
                    modal.phase = InstallPhase::Ready;
                    cx.emit(FormatterInstallEvent::InstallCancelled);
                }
                Err(err) => {
                    tracing::warn!(tool = modal.tool, %err, "formatter install failed");
                    modal.phase = InstallPhase::Failed(err.to_string());
                    cx.notify();
                }
            });
        }));
    }
}
