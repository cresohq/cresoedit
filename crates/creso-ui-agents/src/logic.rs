//! Starting and ending what looks after the chats, for the program around the editor.
//!
//! Everything else reads the copy and sends commands ([`crate::chats`]).

use async_channel::Receiver;
use creso_kit::App;

use crate::link::{self, Link};

/// Whether this program is connected to the chats, or will be.
#[must_use]
pub fn is_running(cx: &App) -> bool {
    cx.has_global::<Link>()
}

/// Whether the chats are looked after right now, by a program that goes on without this one.
#[must_use]
pub fn is_connected(cx: &App) -> bool {
    link::state(cx).is_some_and(link::ManagerState::is_running)
}

/// Ends the connection to the chats.
///
/// The chat manager saves them, and its agents go on. Each receiver closes when something is
/// done: everything was sent, or a place an extension provides for an agent is closed.
pub fn shutdown(cx: &mut App) -> Vec<Receiver<()>> {
    let mut waits = crate::targets::close_all(cx);
    waits.extend(link::disconnect(cx));
    waits
}
