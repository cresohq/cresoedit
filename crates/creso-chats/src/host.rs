//! What belongs to the editor.
//!
//! Open files, dialogs, extensions, the local history, Creso Pilot, and environments: the chat
//! logic reaches them only through these two traits, and every call says what happens when there
//! is no editor.

use std::path::Path;

use creso_agents::{AgentProfilesConfig, CwdRestore, SessionLaunchSpec};
use creso_core::AppConfig;
use creso_history::ChatFileChange;
use creso_remote::{PilotControl, RoutineAction, RoutineReply};

use crate::agent_registry::AgentRegistry;
use crate::agent_registry::TurnActivity;
use crate::agent_registry::targets::{Target, Updates};
use crate::clients::ClientId;
use crate::context::{ReadCx, Task};
pub use creso_chats_client::mcp::{DelegationTools, SessionMcp};
use creso_chats_client::protocol::Batch;

/// What the logic asks the editor. The answers here hold when there is no editor.
pub trait ReadEditor {
    /// The settings. Without an editor: none, and every feature keeps its default.
    fn config(&self) -> Option<&AppConfig> {
        None
    }

    /// The accounts and preferences of the agent CLIs. Without them no chat can start.
    fn profiles(&self) -> Option<&AgentProfilesConfig>;

    /// The environment of an agent for `project`: `own`, and what the environments of the project
    /// add. Without an editor: only `own`.
    fn launch_environment(
        &self,
        _project: &Path,
        own: &[(String, String)],
    ) -> Vec<(String, String)> {
        own.to_vec()
    }

    /// Adds the MCP servers for the chat `chat_id` to `spec`, with the delegation tools if the
    /// chat `delegates`. Without an editor: none.
    fn attach_mcp(
        &self,
        _spec: &mut SessionLaunchSpec,
        _project: &Path,
        _run_cwd: &Path,
        _chat_id: &str,
        _delegates: bool,
    ) -> SessionMcp {
        SessionMcp::default()
    }

    /// The agent of a chat is gone: its access to the MCP server ends. Without an editor there is
    /// no such access.
    fn revoke_chat(&self, _project: &Path, _chat_id: &str) {}

    /// How to create the folder of a chat again when it is missing (a removed worktree). Without
    /// an editor: it stays missing, and the agent reports it.
    fn restore_cwd(
        &self,
        _project: &Path,
        _run_cwd: &Path,
        _chat_title: &str,
    ) -> Option<CwdRestore> {
        None
    }

    /// Whether the folder at `path` is being renamed: nothing may open, load, or save there.
    /// Without an editor nobody renames folders.
    fn is_moving(&self, _path: &Path) -> bool {
        false
    }

    /// Whether the local history records what the turns of a chat change. Without an editor: no,
    /// and a chat that goes on with another agent gets no list of changed files.
    fn records_history(&self) -> bool {
        false
    }
}

/// What the logic tells the editor. Without an editor nobody listens, unless a call says
/// something else.
pub trait Editor: ReadEditor {
    /// Saves the accounts and preferences of the agent CLIs.
    fn save_profiles(&mut self, profiles: AgentProfilesConfig);

    /// A command for Creso Pilot from the Remote Companion. Without an editor Creso Pilot does
    /// not run, and the command is dropped.
    fn pilot_control(&mut self, _project: &Path, _action: PilotControl) {}

    /// Reads, changes, or runs a routine for the Remote Companion. Without an editor `reply` is
    /// dropped, which answers that there are no routines.
    fn routine_action(&mut self, _project: &Path, _action: RoutineAction, _reply: RoutineReply) {}

    /// Sends the open projects to the Remote Companion, if they changed or with `force`.
    fn sync_remote_workspaces(&mut self, _force: bool) {}

    /// A turn started, changed files, or ended, for the local history.
    fn record_turn_activity(&mut self, _activity: TurnActivity, _project: &Path) {}

    /// Files the turns of a chat changed, read from the local history in the background. Without
    /// an editor: none.
    fn chat_file_changes(&mut self, _project: &Path, _chat_id: &str) -> Task<Vec<ChatFileChange>> {
        Task::ready(Vec::new())
    }

    /// Lets a window that shows `project` read its Git state again. Without one: `false`, and the
    /// logic reads it itself.
    fn refresh_git(&mut self, _project: &Path) -> bool {
        false
    }

    /// What changed for a client that is part of this program.
    fn deliver(&mut self, _client: ClientId, _batch: Batch) {}

    /// Hands over the target the client prepared for the reserved chat `chat_id`, and what it
    /// reports about itself.
    fn take_target(&mut self, _chat_id: &str) -> Option<(Target, Updates)> {
        None
    }
}

/// Adds the MCP servers and the guidance for delegation to `spec`.
pub(crate) fn attach(
    spec: &mut SessionLaunchSpec,
    project: &Path,
    run_cwd: &Path,
    chat_id: &str,
    cx: &ReadCx<'_>,
) -> SessionMcp {
    let delegates = AgentRegistry::chat_delegation_enabled(project, chat_id, cx);
    let mut mcp = cx.attach_mcp(spec, project, run_cwd, chat_id, delegates);
    if mcp.delegation_tools.attached()
        && let Some(guidance) = AgentRegistry::launch_guidance(spec.provider, cx)
    {
        spec.system_instructions = Some(guidance);
        // Codex only applies it when it could read its own configuration, so its first
        // message still carries the guidance; Claude always gets it.
        if spec.provider == creso_agents::ProviderId::Claude {
            mcp.delegation_tools = DelegationTools::Guided;
        }
    }
    mcp
}
