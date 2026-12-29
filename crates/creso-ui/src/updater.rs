//! In-app updates with in-app UI (no OS-native update prompts).
//!
//! macOS updates through Sparkle ([`sparkle`]). Linux looks at the GitHub releases and replaces
//! the installed package itself ([`linux`]). Both share the phases, the toast and the settings
//! row; the backend is picked at compile time.

use std::time::Duration;

use creso_core::APP_VERSION;
use creso_kit::{App, BorrowAppContext, ClipboardItem, Global, Task};
use creso_update::Installed;
use thiserror::Error;
use tracing::{info, warn};

mod linux;
mod release_notes;
mod sparkle;
mod toast;

pub(crate) use release_notes::show_release_notes_on_launch;
pub(crate) use toast::{UpdateAction, render_toast_card};

use linux::{Found, Offer};
use sparkle::{SparkleMode, run_sparkle};
use toast::{ToastFacts, ToastModel, toast_model};

creso_kit::actions!(
    creso,
    [
        #[derive(Eq)]
        CheckForUpdates
    ]
);

/// Lifecycle of an in-app update check / install.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    /// A newer release is available; toast / settings can offer install.
    Available,
    Installing,
    UpToDate,
    /// Windows while in-app updates are off: a manual check has nothing to look for. Not a
    /// failure: new versions are on the release page.
    Unavailable,
    Failed(String),
    /// Linux: the new version is in place and runs after a restart.
    RestartRequired,
    /// Linux: the `.deb` is downloaded and waits for the system's installer.
    InstallerReady,
}

#[derive(Default)]
pub(crate) struct UpdateState {
    pub(crate) phase: UpdatePhase,
    /// User dismissed the corner toast for this session (manual check still shows it).
    dismissed: bool,
    /// Linux: the release the last check found.
    found: Option<Found>,
    /// Linux: what the last install left behind.
    installed: Option<Installed>,
    /// Linux: the daily check. Dropped while automatic checks are off.
    daily_check: Option<Task<()>>,
    /// Windows: "Restart and Install" was chosen; the setup program starts once the app quits.
    install_on_quit: bool,
}

impl Global for UpdateState {}

impl UpdateState {
    /// The toast content for the current phase.
    fn toast(&self) -> Option<ToastModel> {
        let version = self
            .found
            .as_ref()
            .map(|found| found.update.version.to_string());
        let command = match &self.installed {
            Some(Installed::Downloaded { package }) => Some(linux::install_command(package)),
            _ => None,
        };
        let offer = if cfg!(target_os = "macos") {
            Offer::Sparkle
        } else {
            self.found.as_ref().map_or(Offer::ReleasePage, Found::offer)
        };
        toast_model(
            &self.phase,
            &ToastFacts {
                offer,
                version: version.as_deref(),
                current: APP_VERSION,
                command: command.as_deref(),
            },
        )
    }
}

/// Delay before the first automatic probe after launch.
const AUTO_CHECK_INITIAL_DELAY: Duration = Duration::from_secs(5);
/// Interval between automatic probes while CresoEdit stays open.
const AUTO_CHECK_INTERVAL: Duration = Duration::from_hours(1);
/// Linux: the first look at the daily check happens once the app has settled.
const DAILY_CHECK_INITIAL_DELAY: Duration = Duration::from_secs(30);
/// Linux: pause after a check before the next one is planned (a failed check is tried again).
const DAILY_CHECK_RETRY_PAUSE: Duration = Duration::from_hours(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckKind {
    Automatic,
    Manual,
}

/// What a check does in a phase.
#[derive(Debug, PartialEq, Eq)]
enum CheckStep {
    /// Ask for the latest release.
    Probe,
    /// Show what is already known again.
    ShowAgain,
    /// Leave everything as it is.
    Skip,
}

/// A running check or install is left alone. An update that is installed or downloaded and
/// waits for the user is never asked for again: the running version is still the old one, so
/// the answer would offer the same release and install it a second time. An update that is
/// only known is asked for again when the user checks, not on the timer.
const fn check_step(phase: &UpdatePhase, kind: CheckKind) -> CheckStep {
    match (phase, kind) {
        (UpdatePhase::RestartRequired | UpdatePhase::InstallerReady, CheckKind::Manual) => {
            CheckStep::ShowAgain
        }
        (UpdatePhase::Checking | UpdatePhase::Installing, _)
        | (
            UpdatePhase::Available | UpdatePhase::RestartRequired | UpdatePhase::InstallerReady,
            CheckKind::Automatic,
        ) => CheckStep::Skip,
        _ => CheckStep::Probe,
    }
}

#[derive(Debug, Error)]
enum UpdateError {
    #[error("Install a CresoEdit release to use in-app updates.")]
    Unbundled,
    #[error("Could not run Sparkle: {0}")]
    Launch(#[from] std::io::Error),
    #[error("Sparkle exited with {status}. {detail}")]
    Sparkle {
        status: std::process::ExitStatus,
        detail: String,
    },
    #[error(transparent)]
    Release(#[from] creso_update::UpdateError),
}

/// Whether this system looks for releases at all: Windows only once a release key is pinned.
fn release_updates() -> bool {
    !cfg!(windows) || creso_update::windows_updates_enabled()
}

pub(crate) fn register(cx: &mut App) {
    cx.set_global(UpdateState::default());
    if cfg!(windows) && release_updates() {
        report_setup_outcome(cx);
        cx.on_app_quit(start_setup_on_quit).detach();
    }
    if cfg!(target_os = "linux") {
        cx.background_executor()
            .spawn(async {
                if let Some(installation) = linux::installation() {
                    creso_update::repair_menu_entry(&installation);
                }
            })
            .detach();
    }
    cx.on_action(|_: &CheckForUpdates, cx| start_check(cx, CheckKind::Manual));
    if cfg!(target_os = "macos") {
        schedule_automatic_check(cx);
    } else {
        let enabled = cx
            .try_global::<crate::app_state::AppState>()
            .is_some_and(|state| state.config.auto_check_updates);
        set_auto_check(enabled, cx);
    }
}

/// Starts a user-initiated update probe (Settings / menu).
pub(crate) fn check_now(cx: &mut App) {
    start_check(cx, CheckKind::Manual);
}

/// Follows the "Check for updates automatically" setting. On Linux the daily check only exists
/// while the setting is on; macOS reads the setting on every probe.
pub(crate) fn set_auto_check(enabled: bool, cx: &mut App) {
    if cfg!(target_os = "macos") || !release_updates() || !cx.has_global::<UpdateState>() {
        return;
    }
    let running = cx.global::<UpdateState>().daily_check.is_some();
    if enabled == running {
        return;
    }
    let task = enabled.then(|| schedule_daily_check(cx));
    cx.update_global::<UpdateState, _>(|state, _| state.daily_check = task);
}

/// The action the settings row offers next to "Check Now", with its label.
pub(crate) fn pending_action(cx: &App) -> Option<(&'static str, UpdateAction)> {
    let state = cx.try_global::<UpdateState>()?;
    if !matches!(
        state.phase,
        UpdatePhase::Available | UpdatePhase::RestartRequired | UpdatePhase::InstallerReady
    ) {
        return None;
    }
    state.toast()?.actions.last().copied()
}

/// Runs a button of the toast or the settings row.
pub(crate) fn run_action(action: UpdateAction, cx: &mut App) {
    match action {
        UpdateAction::Dismiss => dismiss_toast(cx),
        UpdateAction::Install => install_and_relaunch(cx),
        UpdateAction::Restart => {
            match &cx.global::<UpdateState>().installed {
                Some(Installed::Replaced { restart }) => {
                    cx.set_restart_path(restart.clone());
                    cx.restart();
                }
                Some(Installed::Staged { .. }) => {
                    // The normal quit: running saves finish, unsaved tabs are backed up, and tabs
                    // no backup covers are asked about. The setup program starts once the app
                    // really quits (`start_setup_on_quit`); a cancelled quit installs on the next.
                    cx.update_global::<UpdateState, _>(|state, _| state.install_on_quit = true);
                    crate::app_state::quit(cx);
                }
                _ => {}
            }
        }
        UpdateAction::OpenInstaller => {
            if let Some(Installed::Downloaded { package }) = &cx.global::<UpdateState>().installed {
                cx.open_with_system(package);
            }
        }
        UpdateAction::CopyInstallCommand => {
            if let Some(Installed::Downloaded { package }) = &cx.global::<UpdateState>().installed {
                let command = linux::install_command(package);
                cx.write_to_clipboard(ClipboardItem::new_string(command));
            }
        }
        UpdateAction::OpenReleasePage => {
            let page = cx
                .global::<UpdateState>()
                .found
                .as_ref()
                .map(|found| found.update.page_url.clone());
            if let Some(page) = page {
                cx.open_url(&page);
            }
            dismiss_toast(cx);
        }
    }
}

/// Hides the corner toast for this session without clearing the available state.
pub(crate) fn dismiss_toast(cx: &mut App) {
    cx.update_global::<UpdateState, _>(|state, _| match state.phase {
        // Ignore dismiss while the update is still installing.
        UpdatePhase::Installing => {}
        // Linux: the answer to a manual check was read. A later update shows its toast again.
        UpdatePhase::UpToDate | UpdatePhase::Unavailable | UpdatePhase::Failed(_)
            if !cfg!(target_os = "macos") =>
        {
            state.phase = UpdatePhase::Idle;
        }
        _ => state.dismissed = true,
    });
}

/// Whether an update is being installed.
pub(crate) fn is_installing(cx: &App) -> bool {
    cx.try_global::<UpdateState>()
        .is_some_and(|state| state.phase == UpdatePhase::Installing)
}

/// Downloads and installs the update. macOS relaunches through Sparkle (terminates this
/// process); Linux replaces the installed package and then offers a restart.
pub(crate) fn install_and_relaunch(cx: &mut App) {
    if matches!(
        cx.global::<UpdateState>().phase,
        UpdatePhase::Installing | UpdatePhase::Checking
    ) {
        return;
    }
    set_phase(UpdatePhase::Installing, cx);
    let found = cx.global::<UpdateState>().found.clone();
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let result = background
            .spawn(async move { install(found.as_ref()) })
            .await;
        cx.update(|cx| match result {
            Ok(None) => {
                // Sparkle should have terminated us; if we are still running, surface a hint.
                set_phase(
                    UpdatePhase::Failed(
                        tr!("updater.updater.update_installer_started_quit").to_owned(),
                    ),
                    cx,
                );
            }
            Ok(Some(installed)) => {
                let phase = match installed {
                    Installed::Replaced { .. } | Installed::Staged { .. } => {
                        UpdatePhase::RestartRequired
                    }
                    Installed::Downloaded { .. } => UpdatePhase::InstallerReady,
                };
                cx.update_global::<UpdateState, _>(|state, _| {
                    state.installed = Some(installed);
                    state.dismissed = false;
                    state.phase = phase;
                });
            }
            Err(error) => {
                warn!(%error, "CresoEdit update install failed");
                cx.update_global::<UpdateState, _>(|state, _| {
                    // Linux shows the failure as a toast, also after "Later" on the offer.
                    if !cfg!(target_os = "macos") {
                        state.dismissed = false;
                    }
                    state.phase = UpdatePhase::Failed(error.to_string());
                });
            }
        });
    })
    .detach();
}

/// Installs with the platform's backend. `None` when the backend relaunches the app itself.
/// Background only.
fn install(found: Option<&Found>) -> Result<Option<Installed>, UpdateError> {
    if cfg!(target_os = "macos") {
        run_sparkle(SparkleMode::InstallAndRelaunch).map(|_| None)
    } else {
        linux::install(found).map(Some)
    }
}

/// What a look for updates found.
enum Probe {
    UpToDate,
    /// This build does not update itself (Windows without a pinned release key).
    Unavailable,
    /// A newer release. Linux knows which one; Sparkle keeps that to itself.
    Available(Option<Found>),
}

/// Looks for an update with the platform's backend. Background only.
fn probe(kind: CheckKind) -> Result<Probe, UpdateError> {
    if !release_updates() {
        return Ok(Probe::Unavailable);
    }
    if cfg!(target_os = "macos") {
        let available = run_sparkle(SparkleMode::Probe)?;
        Ok(if available {
            Probe::Available(None)
        } else {
            Probe::UpToDate
        })
    } else {
        let found = linux::probe(kind == CheckKind::Automatic)?;
        Ok(found.map_or(Probe::UpToDate, |found| Probe::Available(Some(found))))
    }
}

fn schedule_automatic_check(cx: &App) {
    cx.spawn(async move |cx| {
        let mut delay = AUTO_CHECK_INITIAL_DELAY;
        loop {
            cx.background_executor().timer(delay).await;
            delay = AUTO_CHECK_INTERVAL;
            cx.update(|cx| {
                if !cx.has_global::<crate::app_state::AppState>() {
                    return;
                }
                if !cx
                    .global::<crate::app_state::AppState>()
                    .config
                    .auto_check_updates
                {
                    return;
                }
                start_check(cx, CheckKind::Automatic);
            });
        }
    })
    .detach();
}

/// Linux: checks once a day, counted across restarts. The task sleeps until the check is due
/// and ends for a build that no package installed.
fn schedule_daily_check(cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        let background = cx.background_executor().clone();
        background.timer(DAILY_CHECK_INITIAL_DELAY).await;
        loop {
            let due = background
                .spawn(async { linux::seconds_until_check_due() })
                .await;
            match due {
                None => return,
                Some(0) => {
                    cx.update(|cx| start_check(cx, CheckKind::Automatic));
                    background.timer(DAILY_CHECK_RETRY_PAUSE).await;
                }
                Some(seconds) => background.timer(Duration::from_secs(seconds)).await,
            }
        }
    })
}

/// What a check shows when it is done: a manual one answers, an automatic one stays quiet.
fn answer(phase: UpdatePhase, kind: CheckKind) -> UpdatePhase {
    match kind {
        CheckKind::Manual => phase,
        CheckKind::Automatic => UpdatePhase::Idle,
    }
}

fn start_check(cx: &mut App, kind: CheckKind) {
    let step = check_step(&cx.global::<UpdateState>().phase, kind);
    if step == CheckStep::Skip {
        return;
    }
    if kind == CheckKind::Manual {
        cx.update_global::<UpdateState, _>(|state, _| {
            state.dismissed = false;
        });
    }
    if step == CheckStep::ShowAgain {
        return;
    }
    set_phase(UpdatePhase::Checking, cx);
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let result = background.spawn(async move { probe(kind) }).await;
        cx.update(|cx| match result {
            Ok(Probe::Available(found)) => {
                info!("CresoEdit update available");
                cx.update_global::<UpdateState, _>(|state, _| {
                    state.found = found;
                    state.phase = UpdatePhase::Available;
                });
            }

            Ok(Probe::Unavailable) => set_phase(answer(UpdatePhase::Unavailable, kind), cx),
            Ok(Probe::UpToDate) => {
                if kind == CheckKind::Manual {
                    set_phase(UpdatePhase::UpToDate, cx);
                } else {
                    set_phase(UpdatePhase::Idle, cx);
                }
            }
            Err(UpdateError::Unbundled) if kind == CheckKind::Automatic => {
                set_phase(UpdatePhase::Idle, cx);
            }
            Err(error) => {
                if kind == CheckKind::Automatic {
                    warn!(%error, "Automatic CresoEdit update check failed");
                    set_phase(UpdatePhase::Idle, cx);
                } else {
                    warn!(%error, "CresoEdit update check failed");
                    set_phase(UpdatePhase::Failed(error.to_string()), cx);
                }
            }
        });
    })
    .detach();
}

/// Windows: shows a failed update the setup program reported while CresoEdit was closed. A
/// successful one needs no notice: the release notes of the new version open on their own.
fn report_setup_outcome(cx: &App) {
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let outcome = background.spawn(async { linux::take_setup_outcome() }).await;
        let Some(outcome) = outcome.filter(|outcome| !outcome.ok) else {
            return;
        };
        warn!(version = %outcome.version, message = %outcome.message, "The CresoEdit update failed");
        cx.update(|cx| {
            cx.update_global::<UpdateState, _>(|state, _| {
                state.dismissed = false;
                state.phase = UpdatePhase::Failed(tr!("updater.updater.cresoedit_was_not_installed", version = outcome.version, message = outcome.message));
            });
        });
    })
    .detach();
}

/// Windows: starts the staged setup program when the app quits after "Restart and Install".
/// Setup waits for this process to exit, installs, and starts CresoEdit again.
fn start_setup_on_quit(cx: &mut App) -> Task<()> {
    let staged = cx.try_global::<UpdateState>().and_then(|state| {
        match (&state.installed, state.install_on_quit) {
            (Some(Installed::Staged { setup }), true) => Some(setup.clone()),
            _ => None,
        }
    });
    // Started right here, not on a task: the app exits once its quit tasks ran or after a short
    // timeout, and a task could be cut off. Starting a program does not wait for it.
    if let Some(setup) = staged
        && let Err(error) = creso_update::start_setup(&setup, &linux::setup_result_path())
    {
        // Nothing was changed: the downloaded setup stays and the next check offers it again.
        warn!(%error, "Could not start the CresoEdit setup program");
    }
    cx.background_executor().spawn(async {})
}

fn set_phase(phase: UpdatePhase, cx: &mut App) {
    cx.update_global::<UpdateState, _>(|state, _| {
        state.phase = phase;
    });
}

#[cfg(test)]
mod tests {
    use super::{CheckKind, CheckStep, UpdatePhase, answer, check_step};

    #[test]
    fn a_check_never_replaces_an_update_that_waits_for_the_user() {
        for waiting in [UpdatePhase::RestartRequired, UpdatePhase::InstallerReady] {
            assert_eq!(
                check_step(&waiting, CheckKind::Manual),
                CheckStep::ShowAgain
            );
            assert_eq!(check_step(&waiting, CheckKind::Automatic), CheckStep::Skip);
        }
        for busy in [UpdatePhase::Checking, UpdatePhase::Installing] {
            assert_eq!(check_step(&busy, CheckKind::Manual), CheckStep::Skip);
            assert_eq!(check_step(&busy, CheckKind::Automatic), CheckStep::Skip);
        }
        // A known update is looked up again by the user, not by the timer.
        assert_eq!(
            check_step(&UpdatePhase::Available, CheckKind::Manual),
            CheckStep::Probe
        );
        assert_eq!(
            check_step(&UpdatePhase::Available, CheckKind::Automatic),
            CheckStep::Skip
        );
        assert_eq!(
            answer(UpdatePhase::Unavailable, CheckKind::Manual),
            UpdatePhase::Unavailable
        );
        assert_eq!(
            answer(UpdatePhase::Unavailable, CheckKind::Automatic),
            UpdatePhase::Idle
        );
        for idle in [
            UpdatePhase::Idle,
            UpdatePhase::UpToDate,
            UpdatePhase::Unavailable,
            UpdatePhase::Failed(String::from("offline")),
        ] {
            assert_eq!(check_step(&idle, CheckKind::Manual), CheckStep::Probe);
            assert_eq!(check_step(&idle, CheckKind::Automatic), CheckStep::Probe);
        }
    }
}
