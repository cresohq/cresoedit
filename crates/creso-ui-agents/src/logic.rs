//! What the program that runs the chat logic does with it besides showing chats.
//!
//! It starts and ends it. Everything else reads the copy and sends commands ([`crate::chats`]).

use std::path::PathBuf;

use async_channel::Receiver;
use creso_chats::agent_registry::{AgentRegistry, SharedCliState};
use creso_kit::App;

use crate::editor::{AppChats as _, Shared};

/// Starts to look after the agent CLIs.
pub fn init_clis(cx: &mut App) {
    SharedCliState::init(&mut cx.chats());
}

/// Starts the chat logic. The projects `pinned` stay loaded for the Remote Companion.
pub fn init(pinned: &[PathBuf], cx: &mut App) {
    AgentRegistry::init(pinned, &mut cx.chats());
}

/// Whether the chat logic runs.
#[must_use]
pub fn is_running(cx: &App) -> bool {
    cx.has_global::<Shared<AgentRegistry>>()
}

/// Ends every agent and saves the chats. Each receiver closes once a place an extension provides
/// for an agent is closed.
pub fn shutdown(cx: &mut App) -> Vec<Receiver<()>> {
    let targets = crate::targets::close_all(cx);
    AgentRegistry::shutdown_all(&mut cx.chats());
    targets
}
