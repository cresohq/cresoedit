//! Installs and removes the `cresocli` terminal program (Linux and macOS), for Settings →
//! Application → Terminal Command and the command palette. Not to be confused with the
//! `cresoedit` command that opens the editor ([`crate::shell_command`]).
//!
//! Nothing exists until the settings row is shown or the command runs. All work happens on the
//! background executor. The state is one for the whole app, so two windows never install at once
//! and closing Settings does not lose the outcome.

use std::path::Path;
use std::time::{Duration, Instant};

use creso_core::APP_VERSION;
use creso_kit::{App, Context, Global, Subscription, Window};
use creso_update::{CliReport, ManagedCli, UpdateError, Version};

use crate::home_path::compact_home_path;
use crate::settings_modal::SettingsCategory;
use crate::workspace::CresoWorkspace;

/// While somebody types into the settings search, an answer this old is good enough.
const FRESH: Duration = Duration::from_secs(30);

/// What the app is doing with `cresocli`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Activity {
    #[default]
    None,
    Looking,
    Installing,
    Removing,
}

/// What is known about `cresocli` on this computer.
#[derive(Default)]
pub(crate) struct CliCommand {
    pub(crate) activity: Activity,
    /// The last answer; `None` before the first one.
    pub(crate) report: Option<CliReport>,
    /// Why the last installation or removal failed.
    pub(crate) error: Option<String>,
    looked_at: Option<Instant>,
    /// Counts what was started, so that a search an installation overtook is ignored.
    ticket: u64,
}

impl Global for CliCommand {}

impl CliCommand {
    const fn is_changing(&self) -> bool {
        matches!(self.activity, Activity::Installing | Activity::Removing)
    }

    /// Notes that `activity` begins and returns its ticket; `None` while a change is running.
    /// A search keeps the last error in view.
    fn begin(&mut self, activity: Activity) -> Option<u64> {
        if self.is_changing() {
            return None;
        }
        self.activity = activity;
        if activity != Activity::Looking {
            self.error = None;
        }
        self.ticket += 1;
        Some(self.ticket)
    }

    /// Takes the answer of the activity with this `ticket`, unless a later one began.
    fn finish(&mut self, ticket: u64, report: CliReport, error: Option<String>) -> bool {
        if ticket != self.ticket {
            return false;
        }
        // What went wrong earlier no longer matters once something else is installed.
        let same = self.report.as_ref() == Some(&report);
        self.error = error.or_else(|| self.error.take().filter(|_| same));
        self.activity = Activity::None;
        self.report = Some(report);
        self.looked_at = Some(Instant::now());
        true
    }

    /// Whether a search has to look again: not while something runs, nor right after an answer.
    fn is_stale(&self) -> bool {
        self.activity == Activity::None && self.looked_at.is_none_or(|at| at.elapsed() > FRESH)
    }
}

fn managed() -> Option<ManagedCli> {
    Some(ManagedCli::new(
        &dirs::home_dir()?,
        &creso_core::app_state_dir(),
    ))
}

/// Where the app puts the program, for display.
pub(crate) fn place() -> String {
    managed().map_or_else(String::new, |cli| compact_home_path(cli.program()))
}

/// Looks for `cresocli` because its settings row is shown. `always`: also right after the last
/// time.
pub(crate) fn look(always: bool, cx: &mut App) {
    if always || cx.default_global::<CliCommand>().is_stale() {
        run(Activity::Looking, |_| Ok(()), cx);
    }
}

/// Redraws Settings, if it is open in the window of this workspace, when the state changes.
pub(crate) fn redraw_settings(cx: &mut Context<'_, CresoWorkspace>) -> Subscription {
    cx.observe_global::<CliCommand>(|workspace, cx| {
        if workspace.modal.settings().is_some() {
            cx.notify();
        }
    })
}

/// Downloads and installs the `cresocli` of this version.
pub(crate) fn install(cx: &mut App) {
    run(
        Activity::Installing,
        |cli| {
            let version = Version::parse(APP_VERSION).map_err(|_| UpdateError::NoPackage)?;
            match cli.install(&version) {
                // Not a failure: the report says where it is.
                Err(UpdateError::CliExists(_)) => Ok(()),
                other => other,
            }
        },
        cx,
    );
}

/// Removes the `cresocli` this app installed.
pub(crate) fn remove(cx: &mut App) {
    run(Activity::Removing, ManagedCli::remove, cx);
}

/// The palette command: shows the settings row and installs.
pub(crate) fn show_and_install(
    workspace: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    workspace.open_settings_at(SettingsCategory::Application, window, cx);
    install(cx);
}

/// Runs `change` on the background executor, then looks at what is there.
fn run(
    activity: Activity,
    change: impl FnOnce(&ManagedCli) -> Result<(), UpdateError> + Send + 'static,
    cx: &mut App,
) {
    let Some(ticket) = cx.default_global::<CliCommand>().begin(activity) else {
        return;
    };
    cx.spawn(async move |cx| {
        let (result, report) = cx
            .background_executor()
            .spawn(async move {
                managed().map_or_else(
                    || (Err(UpdateError::NoPackage), CliReport::default()),
                    |cli| (change(&cli), cli.look()),
                )
            })
            .await;
        cx.update(|cx| {
            let message = outcome(activity, &result, &report);
            let error = message.clone().and_then(Result::err);
            let taken = cx
                .default_global::<CliCommand>()
                .finish(ticket, report, error);
            if let Err(err) = &result {
                tracing::warn!(?activity, %err, "Could not change the cresocli command");
            }
            // Also in the status bar: Settings may be closed by now.
            if taken && let Some(message) = message {
                crate::shell_command::report(message, cx);
            }
        });
    })
    .detach();
}

/// What to tell the user after `activity`: `Ok` for information, `Err` for an error.
fn outcome(
    activity: Activity,
    result: &Result<(), UpdateError>,
    report: &CliReport,
) -> Option<Result<String, String>> {
    match (activity, result) {
        (Activity::None | Activity::Looking, _) => None,
        (Activity::Installing, Ok(())) => Some(Ok(status(report))),
        (Activity::Removing, Ok(())) => Some(Ok(tr!("settings.cli_command.removed").to_owned())),
        (Activity::Removing, Err(err)) => {
            Some(Err(tr!("settings.cli_command.could_not_remove", err)))
        }
        (Activity::Installing, Err(err)) => Some(Err(install_error(err))),
    }
}

fn install_error(err: &UpdateError) -> String {
    match err {
        UpdateError::NoPackage => {
            tr!("settings.cli_command.not_available", version = APP_VERSION)
        }
        UpdateError::NotWritable(folder) => tr!(
            "settings.cli_command.no_permission",
            folder = compact_home_path(folder)
        ),
        err => tr!("settings.cli_command.could_not_install", err),
    }
}

/// Which `cresocli` is installed, in one or two sentences.
pub(crate) fn status(report: &CliReport) -> String {
    let Some(cli) = &report.cli else {
        return tr!("settings.cli_command.not_installed", path = place());
    };
    let path = compact_home_path(&cli.path);
    match (&cli.version, cli.by_app) {
        (Some(version), true) => tr!("settings.cli_command.installed_by_app", version, path),
        (Some(version), false) => tr!("settings.cli_command.installed_otherwise", version, path),
        (None, true) => tr!("settings.cli_command.does_not_start", path),
        (None, false) => tr!("settings.cli_command.something_is_there", path),
    }
}

/// The sentence above the line to add to the shell's settings.
pub(crate) fn path_hint(report: &CliReport) -> Option<(String, &'static str)> {
    let hint = report.path_hint?;
    let folder = report.cli.as_ref()?.path.parent().map(Path::to_path_buf)?;
    let text = tr!(
        "settings.cli_command.not_in_path",
        folder = compact_home_path(&folder),
        file = hint.file
    );
    Some((text, hint.line))
}

#[cfg(test)]
mod tests;
