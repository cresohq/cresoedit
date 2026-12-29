//! Sanitize child-process environments before spawning external commands.
//!
//! When CresoEdit runs from a Linux `AppImage`, the `AppImage` runtime exports
//! `ARGV0`, `APPIMAGE`, `APPDIR`, and `OWD` before executing `AppRun`.
//! CresoEdit keeps `APPIMAGE` in its own process environment so the Linux
//! updater can still detect and replace the running `AppImage`, but child
//! processes must not inherit these variables: in particular, `zsh` treats an
//! exported `ARGV0` as `argv[0]` of every external command it executes, which
//! breaks `rustup` proxies (`cargo`, `rustc`), multi-call binaries, and
//! toolchain shims.

use std::process::Command;

#[cfg(windows)]
mod windows_subsystem;

/// Environment variables exported by the `AppImage` runtime that must not leak
/// into child processes.
pub const APPIMAGE_VARS: [&str; 4] = ["ARGV0", "APPIMAGE", "APPDIR", "OWD"];

/// The startup-notification tokens a launcher gives CresoEdit.
///
/// They belong to that one launch: a child that inherits them (a `cresoedit` typed in the
/// integrated terminal, a browser) would present an old token and be kept
/// behind by the window manager instead of coming to the front.
pub const LAUNCH_TOKEN_VARS: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

/// Whether `name` is a portable environment variable name (`[A-Za-z_][A-Za-z0-9_]*`), which every
/// shell can export.
pub fn is_valid_name(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// In place of a value: the program starts without the variable. No real value can be this.
pub const UNSET: &str = "\0";

/// Sets `variables` for `command`, or removes the ones that are [`UNSET`].
pub fn apply<'a>(command: &mut Command, variables: impl IntoIterator<Item = &'a (String, String)>) {
    for (name, value) in variables {
        if value == UNSET {
            command.env_remove(name);
        } else {
            command.env(name, value);
        }
    }
}

/// `CREATE_NO_WINDOW` (Windows process creation flag).
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Starts `command` without a console window of its own when CresoEdit itself has none.
///
/// The Windows package's `cresoedit.exe` has no console, so every console program it starts
/// without this flag opens a visible console window, even when CresoEdit reads its output
/// through pipes. Use it for helpers whose output CresoEdit reads (`git`, `gh`, formatters), not
/// for programs that should show a window. Their own children share the hidden console. A
/// console build (development builds, tests, `bin\cresoedit.exe`) lets them share its own
/// console, which starts them faster.
#[cfg(windows)]
pub fn hide_console(command: &mut Command) {
    if windows_subsystem::runs_without_console() {
        std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
    }
}

/// Other platforms do not create a console window for child processes.
#[cfg(not(windows))]
pub const fn hide_console(_command: &mut Command) {}

/// Removes `AppImage` runtime variables and launch tokens from `command`'s
/// environment without mutating CresoEdit's own process environment.
pub fn sanitize(command: &mut Command) {
    sanitize_with(|var| {
        command.env_remove(var);
    });
}

/// Calls `remove` for every variable in [`APPIMAGE_VARS`] and [`LAUNCH_TOKEN_VARS`].
///
/// Use this for non-`std::process::Command` builders such as
/// `portable_pty::CommandBuilder` so all child-process launchers share one
/// authoritative variable list.
pub fn sanitize_with(mut remove: impl FnMut(&str)) {
    for var in APPIMAGE_VARS.into_iter().chain(LAUNCH_TOKEN_VARS) {
        remove(var);
    }
}

/// Whether `name` is one of the variables [`sanitize`] removes.
#[must_use]
pub fn is_private(name: &str) -> bool {
    APPIMAGE_VARS.contains(&name) || LAUNCH_TOKEN_VARS.contains(&name)
}

/// Whether two names mean the same variable. Windows ignores upper and lower case.
#[must_use]
pub fn is_same_name(one: &str, other: &str) -> bool {
    one == other || (cfg!(windows) && one.eq_ignore_ascii_case(other))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::error::Error;
    use std::ffi::OsStr;
    use std::process::Command;

    use super::{APPIMAGE_VARS, LAUNCH_TOKEN_VARS, is_valid_name, sanitize, sanitize_with};

    #[test]
    fn env_key_validation() {
        for key in ["A", "_x", "_A1", "RUST_LOG", "a1"] {
            assert!(is_valid_name(key), "{key}");
        }
        for key in ["", "1A", "A-B", "A B", "Ä", "A=B"] {
            assert!(!is_valid_name(key), "{key}");
        }
    }

    #[test]
    fn sanitize_with_visits_all_appimage_vars_and_launch_tokens() {
        let mut removed = Vec::new();
        sanitize_with(|var| removed.push(var.to_owned()));
        let expected: Vec<&str> = APPIMAGE_VARS.into_iter().chain(LAUNCH_TOKEN_VARS).collect();
        assert_eq!(removed, expected);
    }

    #[test]
    fn sanitize_marks_all_appimage_vars_removed_on_command() {
        let mut command = Command::new("true");
        for var in APPIMAGE_VARS {
            command.env(var, "/tmp/CresoEdit.AppImage");
        }
        command.env("CRESO_KEEP", "preserved");

        sanitize(&mut command);

        let envs: HashMap<_, _> = command.get_envs().collect();
        for var in APPIMAGE_VARS {
            assert_eq!(envs.get(OsStr::new(var)), Some(&None));
        }
        assert_eq!(
            envs.get(OsStr::new("CRESO_KEEP")),
            Some(&Some(OsStr::new("preserved")))
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_child_without_a_console_window_still_answers_through_pipes() -> Result<(), Box<dyn Error>>
    {
        let mut command = Command::new("cmd");
        command.args(["/D", "/C", "echo", "hidden"]);
        // What `hide_console` sets in the windowed app (the test binary has a console).
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            super::CREATE_NO_WINDOW,
        );
        let output = command.output()?;
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout)?.trim(), "hidden");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn sanitize_removes_appimage_vars_from_child_process() -> Result<(), Box<dyn Error>> {
        let script = "for v in ARGV0 APPIMAGE APPDIR OWD CRESO_KEEP; do \
                      eval \"val=\\${$v-__UNSET__}\"; \
                      printf '%s=%s\\n' \"$v\" \"$val\"; \
                      done";
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(script);
        for var in APPIMAGE_VARS {
            command.env(var, "/tmp/CresoEdit.AppImage");
        }
        command.env("CRESO_KEEP", "preserved");

        sanitize(&mut command);

        let output = command.output()?;
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout)?;
        for var in APPIMAGE_VARS {
            let expected = format!("{var}=__UNSET__");
            assert!(
                stdout.lines().any(|line| line == expected),
                "expected `{expected}` in child env output:\n{stdout}"
            );
        }
        assert!(
            stdout.lines().any(|line| line == "CRESO_KEEP=preserved"),
            "expected CRESO_KEEP to be preserved in child env output:\n{stdout}"
        );
        Ok(())
    }
}
