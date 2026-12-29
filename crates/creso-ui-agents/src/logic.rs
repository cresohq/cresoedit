//! What the program that runs the chat logic does with it besides showing chats.
//!
//! It starts and ends it, and parts of this program serve others from it: the Remote Companion,
//! the built-in MCP server, and moving a project's folder. Views never use this: they read the
//! copy and send commands ([`crate::chats`]).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_channel::Receiver;
use creso_agents::ProviderId;
use creso_agents::creso_mcp::delegation::ResolvedTarget;
use creso_agents::delegation::{DelegationCall, ProbeKey, TargetProblems};
use creso_chats::agent_registry::{AgentRegistry, SharedCliState};
use creso_chats_client::store::StoreError;
use creso_core::FolderMove;
use creso_core::agent_delegation::AgentDelegationSettings;
use creso_git::RepoSummary;
use creso_kit::{App, Task};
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

/// The projects whose chats are loaded.
#[must_use]
pub fn loaded_projects(cx: &App) -> Vec<PathBuf> {
    cx.chat_state::<AgentRegistry>()
        .map_or_default(|registry| registry.workspaces.keys().cloned().collect())
}

/// Whether nothing would be interrupted if the project at `project` were forgotten.
#[must_use]
pub fn can_unload(project: &Path, cx: &App) -> bool {
    AgentRegistry::can_unload(project, &cx.chats_ref())
}

/// Whether the project at `project` is pinned for the Remote Companion; `None` when it is not
/// loaded.
#[must_use]
pub fn loaded_pin(project: &Path, cx: &App) -> Option<bool> {
    AgentRegistry::loaded_pin(project, &cx.chats_ref())
}

/// Stops the idle agents of the project at `project` and forgets it. The task is done once its
/// chats are on disk.
pub fn unload(project: &Path, cx: &mut App) -> Task<Result<(), StoreError>> {
    let saved = AgentRegistry::unload_workspace(project, &mut cx.chats());
    cx.spawn(async move |_| saved.await)
}

/// Notes that the folders of the unloaded `projects` are about to be renamed, and maybe `folders`,
/// in which their chats may run. Nothing may be renamed after an error.
pub fn begin_folder_move(
    projects: Vec<FolderMove>,
    folders: Vec<FolderMove>,
    cx: &App,
) -> Task<Result<(), StoreError>> {
    let begun = AgentRegistry::begin_folder_move(projects, folders, &cx.chats_ref());
    cx.spawn(async move |_| begun.await)
}

/// Takes the chats along to the folders that were renamed since [`begin_folder_move`]. Call it
/// also when none was.
pub fn finish_folder_move(cx: &App) -> Task<Result<(), StoreError>> {
    let finished = AgentRegistry::finish_folder_move(&cx.chats_ref());
    cx.spawn(async move |_| finished.await)
}

/// Loads a project again after [`unload`], also without a window.
pub fn reload(project: PathBuf, pinned: bool, cx: &mut App) {
    AgentRegistry::reload_workspace(project, pinned, &mut cx.chats());
}

/// Keeps exactly the projects `pinned` loaded for the Remote Companion.
pub fn set_pinned_projects(pinned: &[PathBuf], cx: &mut App) {
    AgentRegistry::set_pinned_projects(pinned, &mut cx.chats());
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

/// Whether the agent of a chat may delegate to others.
#[must_use]
pub fn delegation_enabled(project: &Path, chat_id: &str, cx: &App) -> bool {
    AgentRegistry::chat_delegation_enabled(project, chat_id, &cx.chats_ref())
}

/// Starts a delegated run for `call`, or acts on an earlier one.
pub fn delegate(call: DelegationCall, cx: &mut App) {
    AgentRegistry::delegate(call, &mut cx.chats());
}

/// What a chat may delegate to, and what is known to keep a target from working.
#[derive(Debug)]
pub struct DelegationTargets {
    pub targets: Vec<ResolvedTarget>,
    /// The provider of the chat that asks, when the chat is open.
    pub chat_provider: Option<ProviderId>,
    pub problems: TargetProblems,
}

/// What the chat `chat_id` may delegate to.
#[must_use]
pub fn delegation_targets(
    project: &Path,
    chat_id: &str,
    settings: &AgentDelegationSettings,
    cx: &App,
) -> DelegationTargets {
    let cx = &cx.chats_ref();
    DelegationTargets {
        targets: AgentRegistry::delegation_targets(settings, cx),
        chat_provider: AgentRegistry::chat_provider(project, chat_id, cx),
        problems: AgentRegistry::target_problems(cx),
    }
}

/// Remembers why targets are not ready, as a check just found.
pub fn record_target_readiness(results: Vec<(ProbeKey, Option<String>)>, cx: &mut App) {
    AgentRegistry::record_target_readiness(results, &mut cx.chats());
}
