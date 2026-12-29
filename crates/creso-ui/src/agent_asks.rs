//! The notification that an agent waits for an answer while no editor is open, and the way from
//! a click on it to the chat. The chat manager shows it, on Linux and macOS.

use creso_chats_client::asks::AgentAsks;
use creso_core::AppConfig;
use creso_core::launch::ChatLink;
use tracing::warn;

/// Shows the notification. Dropping what it returns takes it back.
///
/// For the chat manager: it blocks for the desktop.
#[must_use]
pub fn tell_agent_asks(asks: &AgentAsks) -> Option<Box<dyn Send>> {
    // The settings may have changed since the manager started.
    crate::interface_language::activate(&AppConfig::load_default_or_default().config.language);
    let title = tr!("app.agent_asks.title");
    let body = body(&asks.title, &project_name(&asks.chat));
    let shown = show(asks, title, &body);
    shown
        .inspect_err(|err| warn!(%err, "Could not show that an agent waits for an answer"))
        .ok()
}

fn project_name(chat: &ChatLink) -> String {
    creso_chats_client::project::display_name(&chat.project)
}

fn body(title: &str, project: &str) -> String {
    match title.trim() {
        "" => project.to_owned(),
        title => tr!("app.agent_asks.body", title, project),
    }
}

#[cfg(target_os = "linux")]
fn show(asks: &AgentAsks, title: &str, body: &str) -> Result<Box<dyn Send>, String> {
    use creso_core::system_notice::{NoticeText, SystemNotice};

    let text = NoticeText {
        title,
        body,
        click: tr!("app.agent_asks.open"),
    };
    let (program, chat) = (asks.program.clone(), asks.chat.clone());
    SystemNotice::show(text, move |token| open(&program, &chat, token))
        .map(|notice| Box::new(notice) as Box<dyn Send>)
        .map_err(|err| err.to_string())
}

/// Starts the editor with the chat, or shows it in the one that runs by now.
#[cfg(target_os = "linux")]
#[expect(
    clippy::disallowed_methods,
    reason = "runs on the thread of the notification, in the chat manager"
)]
fn open(program: &std::path::Path, chat: &ChatLink, token: Option<String>) {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    let mut command = Command::new(program);
    creso_core::child_env::sanitize(&mut command);
    if let Some(token) = token {
        command.env(creso_core::LaunchActivation::XDG_ACTIVATION_TOKEN, token);
    }
    command
        .arg(chat.argument())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // It goes on when the manager ends.
        .process_group(0);
    match command.spawn() {
        Ok(mut editor) => {
            if let Err(err) = editor.wait() {
                warn!(%err, "Could not wait for the editor");
            }
        }
        Err(err) => warn!(%err, "Could not open the chat of an agent that asks"),
    }
}

/// The system starts the app at a click, or tells the one that runs ([`hear_clicks`]).
#[cfg(target_os = "macos")]
fn show(asks: &AgentAsks, title: &str, body: &str) -> Result<Box<dyn Send>, String> {
    use creso_kit::platform::{post_system_notification, withdraw_system_notification};

    struct Shown(String);

    impl Drop for Shown {
        fn drop(&mut self) {
            withdraw_system_notification(&self.0);
        }
    }

    let tag = asks.chat.to_string();
    post_system_notification(&creso_kit::SystemNotification {
        tag: tag.clone().into(),
        title: title.to_owned().into(),
        body: body.to_owned().into(),
        actions: Vec::new(),
    })?;
    Ok(Box::new(Shown(tag)))
}

/// Without a manager that outlives the editor nobody asks for this.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn show(_: &AgentAsks, _: &str, _: &str) -> Result<Box<dyn Send>, String> {
    Err(String::from("Unsupported"))
}

/// Calls `open` with the chat of a notification that is clicked, also of the one that started
/// this app.
#[cfg(target_os = "macos")]
pub(crate) fn hear_clicks(open: impl Fn(ChatLink) + 'static, cx: &creso_kit::App) {
    cx.on_system_notification_response(move |response, _| {
        if let Some(chat) = ChatLink::parse(&response.tag) {
            open(chat);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::body;

    #[test]
    fn the_notification_names_the_chat_and_its_project() {
        assert_eq!(body(" Fix the login ", "shop"), "“Fix the login” in shop");
        assert_eq!(body("", "shop"), "shop");
    }
}
