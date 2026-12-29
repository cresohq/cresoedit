//! A notification of the Linux desktop for a program without a window. It stays until somebody
//! answers it, and a click says what was clicked with the right to come to the front.

use std::collections::HashMap;
use std::thread;

use tracing::warn;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::Value;
use zbus::{MatchRule, Message};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// The action of a click on the notification itself.
const CLICK: &str = "default";
/// Never goes away by itself.
const STAYS: i32 = 0;

/// What a notification says.
#[derive(Clone, Copy, Debug)]
pub struct NoticeText<'a> {
    /// The headline.
    pub title: &'a str,
    /// The text below it.
    pub body: &'a str,
    /// What a click does, for desktops that show it as a button.
    pub click: &'a str,
}

/// A notification on the screen. Dropping it takes it back.
#[derive(Debug)]
pub struct SystemNotice {
    connection: Connection,
    id: u32,
}

impl SystemNotice {
    /// Shows a notification. It blocks shortly for the desktop, which calls `on_click` on a
    /// thread of its own, with the token that lets a program it starts take the focus.
    ///
    /// # Errors
    /// When the session has no notifications.
    pub fn show(
        text: NoticeText<'_>,
        on_click: impl FnOnce(Option<String>) + Send + 'static,
    ) -> zbus::Result<Self> {
        Self::show_on(Connection::session()?, text, on_click)
    }

    fn show_on(
        connection: Connection,
        text: NoticeText<'_>,
        on_click: impl FnOnce(Option<String>) + Send + 'static,
    ) -> zbus::Result<Self> {
        // Before the notification exists, so that no answer is missed.
        let signals = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(SERVICE)?
            .path(PATH)?
            .build();
        let signals = MessageIterator::for_match_rule(signals, &connection, None)?;
        let hints: HashMap<&str, Value<'_>> = [
            ("desktop-entry", Value::from("cresoedit")),
            ("urgency", Value::from(1_u8)),
        ]
        .into();
        let actions = [CLICK, text.click];
        let body = (
            "CresoEdit",
            0_u32,
            "cresoedit",
            text.title,
            escaped(text.body),
            actions.as_slice(),
            hints,
            STAYS,
        );
        let answer = connection.call_method(Some(SERVICE), PATH, Some(SERVICE), "Notify", &body)?;
        let id: u32 = answer.body().deserialize()?;
        thread::Builder::new()
            .name(String::from("creso-notice"))
            .spawn(move || wait(signals, id, on_click))
            .map_err(|err| zbus::Error::InputOutput(err.into()))?;
        Ok(Self { connection, id })
    }
}

impl Drop for SystemNotice {
    fn drop(&mut self) {
        // It may be gone already, which some desktops call an error.
        let closed = self.connection.call_method(
            Some(SERVICE),
            PATH,
            Some(SERVICE),
            "CloseNotification",
            &self.id,
        );
        if let Err(err) = closed {
            tracing::debug!(%err, "Could not take a notification back");
        }
    }
}

/// Waits until the notification `id` is clicked or gone.
fn wait(signals: MessageIterator, id: u32, on_click: impl FnOnce(Option<String>)) {
    let mut token = None;
    for signal in signals {
        let signal = match signal {
            Ok(signal) => signal,
            Err(err) => {
                warn!(%err, "Lost the notifications of the desktop");
                return;
            }
        };
        match heard(&signal, id) {
            Some(Heard::Token(new)) => token = Some(new),
            Some(Heard::Clicked) => return on_click(token),
            Some(Heard::Closed) => return,
            None => {}
        }
    }
}

enum Heard {
    Token(String),
    Clicked,
    Closed,
}

/// What a signal says about the notification `id`. The signals tell about all of them.
fn heard(signal: &Message, id: u32) -> Option<Heard> {
    let header = signal.header();
    let body = signal.body();
    let member = header.member()?;
    if member.as_str() == "NotificationClosed" {
        let (closed, _): (u32, u32) = body.deserialize().ok()?;
        return (closed == id).then_some(Heard::Closed);
    }
    let (about, value): (u32, String) = body.deserialize().ok()?;
    match member.as_str() {
        _ if about != id => None,
        "ActivationToken" => Some(Heard::Token(value)),
        "ActionInvoked" => Some(Heard::Clicked),
        _ => None,
    }
}

/// The text without markup, which the body of a notification may have.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests;
