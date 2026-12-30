//! This program as the chat manager: it contains all of it, so `cresocli` works without the
//! editor. Which of the two programs runs it depends on who was started first.

use std::process::ExitCode;

use creso_chats::manager::Parts;
use creso_chats_client::asks::AgentAsks;
use creso_core::{AppConfig, logging};
use creso_ssh::path::plain;
use tracing::{error, warn};

/// Runs the chats of this user when this process was started for that. Call it before any thread
/// starts.
pub(crate) fn run_if_requested() -> Option<ExitCode> {
    creso_manager::manager_requested().then(run)
}

fn run() -> ExitCode {
    logging::report_panics();
    let config = AppConfig::load_default_or_default().config;
    let _log = logging::start(config.log_level, None);
    #[cfg(unix)]
    creso_ssh::place_sockets_with(creso_core::paths::socket_dir);
    let parts = Parts {
        // Only glibc keeps freed memory, and the packages of this program do not use it.
        release: || (),
        icons: |_| None,
        asks: tell_agent_asks,
    };
    match creso_chats::manager::run(parts) {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            error!(%err, "The chat manager could not run");
            ExitCode::FAILURE
        }
    }
}

const ASKS: &str = "An agent needs your answer";

/// Which chat asks, and how to get there from a terminal.
fn asks_body(title: &str, project: &std::path::Path) -> String {
    let project = plain(project);
    let way = format!("Run `cresocli --continue` in {project}");
    match title.trim() {
        "" => way,
        title => format!("“{title}”. {way}"),
    }
}

/// Shows that an agent waits for an answer while no program shows its chat. Blocks.
fn tell_agent_asks(asks: &AgentAsks) -> Option<Box<dyn Send>> {
    let body = asks_body(&asks.title, &asks.chat.project);
    show(ASKS, &body)
        .inspect_err(|err| warn!(%err, "Could not show that an agent waits for an answer"))
        .ok()
}

#[cfg(target_os = "linux")]
fn show(title: &str, body: &str) -> Result<Box<dyn Send>, String> {
    use creso_core::system_notice::{NoticeText, SystemNotice};

    let text = NoticeText {
        title,
        body,
        click: "OK",
    };
    // There is no terminal to open the chat in.
    SystemNotice::show(text, |_| ())
        .map(|notice| Box::new(notice) as Box<dyn Send>)
        .map_err(|err| err.to_string())
}

/// A program without a bundle has no notifications of its own on macOS.
#[cfg(target_os = "macos")]
fn show(title: &str, body: &str) -> Result<Box<dyn Send>, String> {
    use std::process::{Command, Stdio};

    // The texts are arguments, so nothing in them is run.
    const SCRIPT: &str = "on run argv
display notification (item 2 of argv) with title (item 1 of argv)
end run";
    let status = Command::new("/usr/bin/osascript")
        .args(["-e", SCRIPT, title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|err| err.to_string())?;
    if status.success() {
        Ok(Box::new(()))
    } else {
        Err(status.to_string())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn show(_: &str, _: &str) -> Result<Box<dyn Send>, String> {
    Err(String::from("Unsupported"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::asks_body;

    #[test]
    fn the_notification_names_the_chat_and_the_way_there() {
        let project = Path::new("/work/shop");
        let way = "Run `cresocli --continue` in /work/shop";
        assert_eq!(asks_body("", project), way);
        assert_eq!(
            asks_body(" Fix the login ", project),
            format!("“Fix the login”. {way}")
        );
    }
}
