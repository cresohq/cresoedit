//! Desktop notifications through the OS (`osascript` on macOS, `notify-send` on Linux). Windows
//! has no such program: notifications there need an app identity the package does not have yet.

use std::io;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use tracing::{debug, warn};

/// Set once a missing notification program has been reported at `warn`.
static MISSING_PROGRAM_WARNED: AtomicBool = AtomicBool::new(false);

/// How a failed start of the notification program is logged.
#[derive(Debug, PartialEq, Eq)]
enum FailureLog {
    /// First time the program was not found: tell the user how to get it.
    WarnMissing,
    /// Already reported, or another error: `debug` only.
    Debug,
}

fn failure_log(kind: io::ErrorKind, warned: &AtomicBool) -> FailureLog {
    if kind == io::ErrorKind::NotFound && !warned.swap(true, Ordering::Relaxed) {
        FailureLog::WarnMissing
    } else {
        FailureLog::Debug
    }
}

/// Hint for installing the notification program on this OS.
const fn install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "osascript is part of macOS"
    } else {
        "install libnotify-bin (Debian/Ubuntu) or libnotify (Arch, Fedora)"
    }
}

/// Program and arguments that show a notification on this OS.
pub(crate) fn notification_command(title: &str, body: &str) -> (String, Vec<String>) {
    if cfg!(target_os = "macos") {
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            applescript_escape(body),
            applescript_escape(title)
        );
        (String::from("osascript"), vec![String::from("-e"), script])
    } else {
        (
            String::from("notify-send"),
            vec![
                String::from("--app-name=CresoEdit"),
                title.to_owned(),
                body.to_owned(),
            ],
        )
    }
}

fn applescript_escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Whether this platform can show desktop notifications.
pub const DESKTOP_NOTIFICATIONS: bool = !cfg!(windows);

/// Shows a desktop notification (nothing where [`DESKTOP_NOTIFICATIONS`] is `false`). Blocking until the helper exits: call off the UI thread.
pub fn send_desktop_notification(title: &str, body: &str) {
    if !DESKTOP_NOTIFICATIONS {
        return;
    }
    let (program, args) = notification_command(title, body);
    let mut command = Command::new(&program);
    creso_core::child_env::sanitize(&mut command);
    creso_core::child_env::hide_console(&mut command);
    let result = command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(err) = result {
        match failure_log(err.kind(), &MISSING_PROGRAM_WARNED) {
            FailureLog::WarnMissing => warn!(
                program,
                hint = install_hint(),
                "Desktop notifications are off: the notification program was not found"
            ),
            FailureLog::Debug => debug!(%err, program, "Desktop notification failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::sync::atomic::AtomicBool;

    use super::{FailureLog, applescript_escape, failure_log, notification_command};

    #[test]
    fn warns_about_a_missing_program_only_once() {
        let warned = AtomicBool::new(false);
        assert_eq!(
            failure_log(ErrorKind::NotFound, &warned),
            FailureLog::WarnMissing
        );
        assert_eq!(failure_log(ErrorKind::NotFound, &warned), FailureLog::Debug);
        assert_eq!(failure_log(ErrorKind::NotFound, &warned), FailureLog::Debug);
    }

    #[test]
    fn other_errors_stay_at_debug_and_keep_the_warning() {
        let warned = AtomicBool::new(false);
        assert_eq!(
            failure_log(ErrorKind::PermissionDenied, &warned),
            FailureLog::Debug
        );
        assert_eq!(
            failure_log(ErrorKind::NotFound, &warned),
            FailureLog::WarnMissing
        );
    }

    #[test]
    fn escapes_quotes_and_backslashes() {
        assert_eq!(applescript_escape(r#"say "hi" \o/"#), r#"say \"hi\" \\o/"#);
        assert_eq!(applescript_escape("a\u{7}b"), "ab");
    }

    #[test]
    fn builds_a_command_for_this_os() {
        let (program, args) = notification_command("T", "B");
        assert_ne!(program, "");
        assert!(args.iter().any(|arg| arg.contains('T')));
    }
}
