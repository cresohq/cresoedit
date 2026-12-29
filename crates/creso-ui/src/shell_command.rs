//! CresoEdit menu → Install / Uninstall "cresoedit" Command (macOS): puts the `cresoedit` shell
//! command in `/usr/local/bin`, or removes it. See `creso_core::launch::shell_command`.

#[cfg(unix)]
use std::path::Path;

#[cfg(unix)]
use creso_core::launch::shell_command::{self, COMMAND_PATH, ShellCommandError};
use creso_kit::App;

use crate::app_state::AppState;

creso_kit::actions!(
    creso,
    [
        #[derive(Eq)]
        InstallShellCommand,
        #[derive(Eq)]
        UninstallShellCommand
    ]
);

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Install,
    Uninstall,
}

/// Handles the menu actions. Nothing runs until the user picks one.
pub(crate) fn register(cx: &mut App) {
    cx.on_action(|_: &InstallShellCommand, cx| install(cx));
    cx.on_action(|_: &UninstallShellCommand, cx| uninstall(cx));
}

pub(crate) fn install(cx: &App) {
    run(Change::Install, cx);
}

pub(crate) fn uninstall(cx: &App) {
    run(Change::Uninstall, cx);
}

/// Changes the command on the background executor (the password prompt waits for the user), then
/// says how it went in the window in front.
#[cfg(unix)]
fn run(change: Change, cx: &App) {
    cx.spawn(async move |cx| {
        let outcome = cx
            .background_executor()
            .spawn(async move {
                let target = Path::new(COMMAND_PATH);
                match change {
                    Change::Install => {
                        shell_command::install(target, shell_command::run_as_admin).map(|()| true)
                    }
                    Change::Uninstall => {
                        shell_command::uninstall(target, shell_command::run_as_admin)
                    }
                }
            })
            .await;
        let message = message(change, outcome);
        cx.update(|cx| report(message, cx));
    })
    .detach();
}

/// The status message for `outcome`: `Ok` for information, `Err` for an error. `changed` is
/// `false` when there was nothing to remove.
#[cfg(unix)]
fn message(change: Change, outcome: Result<bool, ShellCommandError>) -> Result<String, String> {
    match (change, outcome) {
        (Change::Install, Ok(_)) => Ok(tr!(
            "app.shell_command.installed_the_cresoedit_command_in_run",
            command_path = COMMAND_PATH
        )),
        (Change::Uninstall, Ok(true)) => Ok(tr!(
            "app.shell_command.removed",
            command_path = COMMAND_PATH
        )),
        (Change::Uninstall, Ok(false)) => Ok(String::from(tr!(
            "app.shell_command.the_cresoedit_command_is_not_installed"
        ))),
        (_, Err(ShellCommandError::Cancelled)) => Ok(String::from(tr!(
            "app.shell_command.the_cresoedit_command_was_not_changed"
        ))),
        (Change::Install, Err(err)) => Err(tr!(
            "app.shell_command.could_not_install_the_cresoedit",
            err
        )),
        (Change::Uninstall, Err(err)) => Err(tr!(
            "app.shell_command.could_not_remove_the_cresoedit_command",
            err
        )),
    }
}

/// Shows `message` in the status bar of the window in front.
pub(crate) fn report(message: Result<String, String>, cx: &mut App) {
    let active = cx.active_window().map(|window| window.window_id());
    let windows = &cx.global::<AppState>().windows;
    let Some((handle, workspace)) = windows
        .iter()
        .find(|window| Some(window.window_id) == active)
        .or_else(|| windows.last())
        .and_then(|window| Some((window.handle, window.workspace.upgrade()?)))
    else {
        return;
    };
    let _ = handle.update(cx, |_, _, cx| {
        workspace.update(cx, |workspace, cx| {
            match message {
                Ok(info) => workspace.set_info(info),
                Err(error) => workspace.set_error(error),
            }
            cx.notify();
        });
    });
}

#[cfg(all(test, unix))]
mod tests {
    use std::io;

    use creso_core::launch::shell_command::ShellCommandError;

    use super::{Change, message};

    #[test]
    fn messages_say_what_happened() {
        assert!(
            message(Change::Install, Ok(true)).is_ok_and(|text| text.contains("/usr/local/bin"))
        );
        assert_eq!(
            message(Change::Uninstall, Ok(false)),
            Ok(String::from("The \"cresoedit\" command is not installed."))
        );
        assert!(message(Change::Uninstall, Err(ShellCommandError::Cancelled)).is_ok());
        let denied = ShellCommandError::Io(io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(
            message(Change::Install, Err(denied))
                .is_err_and(|text| text.starts_with("Could not install"))
        );
    }
}

#[cfg(windows)]
fn run(_: Change, cx: &App) {
    cx.spawn(async move |cx| {
        cx.update(|cx| {
            report(
                Err(tr!("app.shell_command.the_macos_shell_command_installer_is").into()),
                cx,
            );
        });
    })
    .detach();
}
