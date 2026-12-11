//! Desktop notifications through the OS (`osascript` on macOS, `notify-send` elsewhere).

use std::process::{Command, Stdio};

use tracing::debug;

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

/// Shows a desktop notification. Blocking until the helper exits: call off the UI thread.
pub fn send_desktop_notification(title: &str, body: &str) {
    let (program, args) = notification_command(title, body);
    let mut command = Command::new(&program);
    creso_core::child_env::sanitize(&mut command);
    let result = command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(err) = result {
        debug!(%err, program, "Desktop notification failed");
    }
}

#[cfg(test)]
mod tests {
    use super::{applescript_escape, notification_command};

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
