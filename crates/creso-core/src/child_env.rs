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

/// Environment variables exported by the `AppImage` runtime that must not leak
/// into child processes.
pub const APPIMAGE_VARS: [&str; 4] = ["ARGV0", "APPIMAGE", "APPDIR", "OWD"];

/// Removes `AppImage` runtime variables from `command`'s environment without
/// mutating CresoEdit's own process environment.
pub fn sanitize(command: &mut Command) {
    sanitize_with(|var| {
        command.env_remove(var);
    });
}

/// Calls `remove` for every variable in [`APPIMAGE_VARS`].
///
/// Use this for non-`std::process::Command` builders such as
/// `portable_pty::CommandBuilder` so all child-process launchers share one
/// authoritative variable list.
pub fn sanitize_with(mut remove: impl FnMut(&str)) {
    for var in APPIMAGE_VARS {
        remove(var);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    #[cfg(unix)]
    use std::error::Error;
    use std::ffi::OsStr;
    use std::process::Command;

    use super::{APPIMAGE_VARS, sanitize, sanitize_with};

    #[test]
    fn sanitize_with_visits_all_appimage_vars() {
        let mut removed = Vec::new();
        sanitize_with(|var| removed.push(var.to_owned()));
        assert_eq!(removed, APPIMAGE_VARS);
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
