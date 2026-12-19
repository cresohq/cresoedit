//! The `cresoedit` command for the macOS Terminal.
//!
//! It is a small shell script in `/usr/local/bin`. It hands its working folder and arguments to
//! the app as one URL ([`super::COMMAND_URL_PREFIX`]) through `open -b`, which finds the app by its
//! bundle identifier: the script names no location, so it keeps working after the app is updated
//! or moved. `open` starts the app when it is not running and returns at once.
//!
//! Options (`--help`, `--version`, unknown ones) go to the app's own binary instead, found the
//! same way without launching the app, so the answer prints in the Terminal. The script names no
//! version either, so an update leaves an installed command alone.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use thiserror::Error;

use super::{COMMAND_URL_PREFIX, MACOS_BUNDLE_ID};

/// Where the command is installed.
pub const COMMAND_PATH: &str = "/usr/local/bin/cresoedit";

/// Marks a script as CresoEdit's own, so only that one is replaced or removed.
const MARKER: &str = "# Installed by CresoEdit (cresoedit-shell-command).";

/// Why the command could not be installed or removed.
#[derive(Debug, Error)]
pub enum ShellCommandError {
    /// Reading or writing a file failed.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// Another program's file is at the command's place.
    #[error("{} was not installed by CresoEdit. Remove it first.", .0.display())]
    Foreign(PathBuf),
    /// The user closed the password prompt.
    #[error("Cancelled.")]
    Cancelled,
    /// The command with administrator rights failed.
    #[error("{0}")]
    Admin(String),
}

/// The text of the command.
#[must_use]
pub fn script() -> String {
    format!(
        r#"#!/bin/sh
# Opens files and folders in CresoEdit: cresoedit [options] [file or folder]...
{MARKER}
# It finds CresoEdit by its bundle identifier, so it keeps working after an update or a move.

# Its binary, when the app at "$1" has one.
binary() {{
    [ -n "$1" ] && [ -x "$1/Contents/MacOS/cresoedit" ] && printf '%s' "$1/Contents/MacOS/cresoedit"
}}
# The app `open -b` would start, looked up without launching it; Spotlight if that fails.
find_binary() {{
    app=$(/usr/bin/osascript -l JavaScript -e "ObjC.import('AppKit'); \$.NSWorkspace.sharedWorkspace.URLForApplicationWithBundleIdentifier('{MACOS_BUNDLE_ID}').path.js" 2>/dev/null)
    binary "${{app%/}}" && return
    /usr/bin/mdfind "kMDItemCFBundleIdentifier == '{MACOS_BUNDLE_ID}'" 2>/dev/null | while IFS= read -r app; do
        case "$app" in
            */.Trash/*) ;;
            *) binary "$app" && break ;;
        esac
    done
}}
# Options such as --help and --version are answered by the app's binary in this Terminal.
for arg in "$@"; do
    case "$arg" in
        --) break ;;
        -*)
            bin=$(find_binary)
            if [ -n "$bin" ]; then
                exec "$bin" "$@"
            fi
            echo "cresoedit: CresoEdit.app was not found." >&2
            exit 1 ;;
    esac
done
encode() {{
    printf '%s' "$1" | od -An -v -tx1 | tr -d ' \n' | sed 's/../%&/g'
}}
url="{COMMAND_URL_PREFIX}cwd=$(encode "$PWD")"
for arg in "$@"; do
    url="$url&arg=$(encode "$arg")"
done
exec /usr/bin/open -b {MACOS_BUNDLE_ID} "$url"
"#
    )
}

/// Whether `content` is a command this app installed.
fn is_ours(content: &[u8]) -> bool {
    String::from_utf8_lossy(content).contains(MARKER)
}

/// Whether `target` is free (`false`) or holds this app's command (`true`).
///
/// # Errors
/// [`ShellCommandError::Foreign`] when something else is there.
fn holds_our_command(target: &Path) -> Result<bool, ShellCommandError> {
    match fs::symlink_metadata(target) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
        Ok(_) => {}
    }
    match fs::read(target) {
        Ok(content) if is_ours(&content) => Ok(true),
        _ => Err(ShellCommandError::Foreign(target.to_path_buf())),
    }
}

/// Writes the command to `target`, replacing an older one of this app.
///
/// Without the rights to write there, `run_as_admin` runs the shell command that does it. An
/// up-to-date command is left alone, so no password is asked for.
///
/// # Errors
/// When another program's file is at `target`, or writing fails.
pub fn install(
    target: &Path,
    run_as_admin: impl FnOnce(&str) -> Result<(), ShellCommandError>,
) -> Result<(), ShellCommandError> {
    if holds_our_command(target)?
        && fs::read(target).is_ok_and(|content| content == script().as_bytes())
    {
        return Ok(());
    }
    let folder = target.parent().unwrap_or_else(|| Path::new("/"));
    match write_script(folder) {
        Ok(file) => {
            file.persist(target).map_err(|err| err.error)?;
            Ok(())
        }
        Err(err) if needs_admin(&err) => {
            let file = write_script(&std::env::temp_dir())?;
            run_as_admin(&format!(
                "/bin/mkdir -p {} && /usr/bin/install -m 755 {} {}",
                sh_quote(&folder.to_string_lossy()),
                sh_quote(&file.path().to_string_lossy()),
                sh_quote(&target.to_string_lossy()),
            ))
        }
        Err(err) => Err(err.into()),
    }
}

/// Removes this app's command from `target`. `false` when none is installed. Without the rights to
/// remove it, `run_as_admin` runs the shell command that does it.
///
/// # Errors
/// When another program's file is at `target`, or removing it fails.
pub fn uninstall(
    target: &Path,
    run_as_admin: impl FnOnce(&str) -> Result<(), ShellCommandError>,
) -> Result<bool, ShellCommandError> {
    if !holds_our_command(target)? {
        return Ok(false);
    }
    match fs::remove_file(target) {
        Ok(()) => Ok(true),
        Err(err) if needs_admin(&err) => {
            run_as_admin(&format!(
                "/bin/rm -f {}",
                sh_quote(&target.to_string_lossy())
            ))?;
            Ok(true)
        }
        Err(err) => Err(err.into()),
    }
}

/// The script in a new executable file in `folder`.
fn write_script(folder: &Path) -> io::Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new()
        .prefix(".cresoedit-")
        .tempfile_in(folder)?;
    file.write_all(script().as_bytes())?;
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    Ok(file)
}

/// `/usr/local/bin` belongs to root unless Homebrew took it over, and may not exist yet.
fn needs_admin(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::PermissionDenied
            | io::ErrorKind::NotFound
            | io::ErrorKind::ReadOnlyFilesystem
    )
}

/// Runs `shell` as root after the system asks for an administrator password.
///
/// # Errors
/// [`ShellCommandError::Cancelled`] when the user cancels the prompt, otherwise when the command
/// cannot be started or fails.
pub fn run_as_admin(shell: &str) -> Result<(), ShellCommandError> {
    let mut command = Command::new("/usr/bin/osascript");
    crate::child_env::sanitize(&mut command);
    let output = command.arg("-e").arg(admin_applescript(shell)).output()?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    // `osascript` reports a cancelled password prompt as error -128.
    if message.contains("(-128)") {
        Err(ShellCommandError::Cancelled)
    } else {
        Err(ShellCommandError::Admin(message))
    }
}

/// The `osascript` program that runs `shell` with administrator privileges.
fn admin_applescript(shell: &str) -> String {
    format!(
        "do shell script {} with prompt {} with administrator privileges",
        applescript_string(shell),
        applescript_string(
            "CresoEdit wants to change the \"cresoedit\" command in /usr/local/bin."
        ),
    )
}

/// `text` as one word for `/bin/sh`.
fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// `text` as a string literal for `osascript`.
fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests;
