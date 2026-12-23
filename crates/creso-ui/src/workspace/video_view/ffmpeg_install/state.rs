//! Where the `FFmpeg` offer of a video tab stands, without UI.

use std::path::PathBuf;

use creso_core::tool_install::{InstallError, InstallSpec};
use creso_media::install::InstallOption;

/// Steps of the offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum InstallPhase {
    /// Looking for a package manager (and, after Retry, for `FFmpeg`).
    Checking,
    /// A package manager is there: offer the Install button.
    Ready,
    /// None is there: show the command and the download page.
    Manual,
    /// The install is running.
    Installing,
    /// Cancel was pressed: the package manager is being stopped.
    Cancelling,
    /// The install failed with this (shortened) output.
    Failed(String),
    /// `FFmpeg` is there; the tab starts over.
    Installed,
}

/// The phase and what was found on this machine.
#[derive(Debug)]
pub(super) struct InstallState {
    phase: InstallPhase,
    option: Option<InstallOption>,
}

impl InstallState {
    /// The offer just appeared; the machine is being checked.
    pub(super) const fn new() -> Self {
        Self {
            phase: InstallPhase::Checking,
            option: None,
        }
    }

    pub(super) const fn phase(&self) -> &InstallPhase {
        &self.phase
    }

    /// The command to show and copy, once known.
    pub(super) fn command_line(&self) -> Option<String> {
        self.option.as_ref().and_then(InstallOption::command_line)
    }

    /// Name of the package manager CresoEdit can run, once found.
    pub(super) const fn installer_name(&self) -> Option<&'static str> {
        match &self.option {
            Some(InstallOption::Automatic { spec, .. }) => Some(spec.installer.display_name()),
            _ => None,
        }
    }

    /// The check ended: `None` when `FFmpeg` is there after all, otherwise the way to install it.
    pub(super) fn checked(&mut self, option: Option<InstallOption>) {
        if self.phase != InstallPhase::Checking {
            return;
        }
        self.phase = match &option {
            None => InstallPhase::Installed,
            Some(InstallOption::Automatic { .. }) => InstallPhase::Ready,
            Some(InstallOption::Manual { .. }) => InstallPhase::Manual,
        };
        self.option = option;
    }

    /// Retry after a manual install; returns whether to check the machine again.
    pub(super) fn retry(&mut self) -> bool {
        let retry = self.phase == InstallPhase::Manual;
        if retry {
            self.phase = InstallPhase::Checking;
        }
        retry
    }

    /// Install or Try Again; returns what to run, or `None` when nothing can start now.
    pub(super) fn start(&mut self) -> Option<(&'static InstallSpec, PathBuf)> {
        if !matches!(self.phase, InstallPhase::Ready | InstallPhase::Failed(_)) {
            return None;
        }
        let Some(InstallOption::Automatic { spec, program }) = &self.option else {
            return None;
        };
        self.phase = InstallPhase::Installing;
        Some((spec, program.clone()))
    }

    /// Cancel; returns whether there is an install to stop.
    pub(super) fn cancel(&mut self) -> bool {
        let running = self.phase == InstallPhase::Installing;
        if running {
            self.phase = InstallPhase::Cancelling;
        }
        running
    }

    /// The install ended.
    pub(super) fn finished(&mut self, result: Result<(), InstallError>) {
        self.phase = match result {
            Ok(()) => InstallPhase::Installed,
            // Also when the package manager failed by itself right after Cancel was pressed.
            Err(InstallError::Cancelled) => InstallPhase::Ready,
            Err(_) if self.phase == InstallPhase::Cancelling => InstallPhase::Ready,
            Err(err) => InstallPhase::Failed(err.to_string()),
        };
    }
}
