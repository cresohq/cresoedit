//! What the program that runs the chat logic does with it besides showing chats.
//!
//! It starts and ends it, and the Remote Companion serves phones from it. Views never use this:
//! they read the copy and send commands ([`crate::chats`]).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use async_channel::Receiver;
use creso_chats::agent_registry::{AgentRegistry, SharedCliState};
use creso_git::RepoSummary;
use creso_kit::App;
use creso_remote::{RemoteCommand, WorkspaceSnapshot};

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
    let targets = AgentRegistry::target_shutdown(&cx.chats_ref());
    AgentRegistry::shutdown_all(&mut cx.chats());
    targets
}

/// The Git state that windows show, by project.
#[derive(Debug, Default)]
pub struct WindowGit(pub HashMap<PathBuf, Arc<RepoSummary>>);

/// What the Remote Companion shows of the projects, as a number that differs when that changed.
#[must_use]
pub fn remote_fingerprint(git: &WindowGit, has_clients: bool, cx: &App) -> u64 {
    AgentRegistry::remote_sync_fingerprint(&git.0, has_clients, &cx.chats_ref())
}

/// What the Remote Companion shows of the projects.
pub fn remote_snapshots(
    git: &WindowGit,
    has_clients: bool,
    cx: &mut App,
) -> BTreeMap<String, WorkspaceSnapshot> {
    AgentRegistry::build_remote_snapshots(&git.0, has_clients, &mut cx.chats())
}

/// Does what a paired phone asks for.
pub fn run_remote_command(command: RemoteCommand, cx: &mut App) {
    AgentRegistry::handle_remote_command(command, &mut cx.chats());
}
