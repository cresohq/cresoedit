//! What belongs to the editor.
//!
//! Open files, dialogs, extensions, the local history, Creso Pilot, and environments: the chat
//! logic reaches them only through these two traits, and every call says what happens when there
//! is no editor.

use std::any::Any;
use std::collections::HashSet;
use std::path::Path;

use creso_agents::{AgentProfilesConfig, CwdRestore, LocalSessionId, SessionLaunchSpec};
use creso_core::AppConfig;
use creso_history::ChatFileChange;
use creso_remote::{PilotControl, RoutineAction, RoutineReply};

use crate::agent_registry::AgentRegistry;
use crate::agent_registry::desktop::DesktopUpdateBatch;
use crate::agent_registry::usage_limit::account_reset::{LimitLift, LimitResetAccount};
use crate::agent_registry::{EphemeralResult, TurnActivity};
use crate::context::{ReadCx, Task};

/// The MCP servers a session was started with, as shown in the agent panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionMcp {
    /// External server labels.
    pub labels: Vec<String>,
    /// External server keys (as agents name them in tool calls) with their labels.
    pub server_labels: Vec<(String, String)>,
    /// Fingerprint of the attached servers, or zero when there are none.
    pub fingerprint: u64,
    /// Whether CresoEdit's built-in MCP server was attached.
    pub builtin_attached: bool,
    /// Whether the chat wanted the delegation tools when its CLI started.
    pub delegate_wanted: bool,
    /// Whether the delegation tools were actually attached, and the guidance with them.
    pub delegation_tools: DelegationTools,
}

/// The delegation tools a session started with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DelegationTools {
    /// None (delegation off, the MCP server not running, or a project on an SSH host).
    #[default]
    Missing,
    /// Attached; the agent still needs the guidance with a message.
    Attached,
    /// Attached, with the guidance in the session's system prompt.
    Guided,
}

impl DelegationTools {
    /// Whether the agent has the delegation tools.
    #[must_use]
    pub const fn attached(self) -> bool {
        !matches!(self, Self::Missing)
    }
}

/// How a registry action interacts with a window's queued-prompt editor.
#[derive(Debug, Clone, Copy)]
pub enum QueueEdit {
    Check { resume_queue: bool },
    Discard,
}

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

    /// Adds the MCP servers for the chat `chat_id` to `spec`. Without an editor: none.
    fn attach_mcp(
        &self,
        _spec: &mut SessionLaunchSpec,
        _project: &Path,
        _run_cwd: &Path,
        _chat_id: &str,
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

    /// The chats of `project` changed: its windows draw what changed.
    fn chats_changed(&mut self, _project: &Path, _update: DesktopUpdateBatch) {}

    /// A second passed while a turn runs: the windows draw their clocks.
    fn tick_clocks(&mut self) {}

    /// The chats of `project` were loaded: `windows` choose one of `visible_chats` and search
    /// again.
    fn chats_loaded(
        &mut self,
        _project: &Path,
        _windows: &HashSet<u64>,
        _visible_chats: Vec<String>,
    ) {
    }

    /// A CLI was installed, updated, or signed in, or that failed.
    fn cli_notice(&mut self, _success: bool, _message: &str) {}

    /// Something every window shows changed (CLIs, accounts, usage).
    fn redraw_all(&mut self) {}

    /// The hidden session `local_id` of `window` ended.
    fn ephemeral_result(
        &mut self,
        _window: u64,
        _local_id: LocalSessionId,
        _result: EphemeralResult,
    ) {
    }

    /// Asks the windows about a queued prompt somebody may be editing. Without an editor nobody
    /// edits it: `false`.
    fn queue_edit(
        &mut self,
        _project: &Path,
        _chat_id: &str,
        _prompt_id: u64,
        _action: QueueEdit,
    ) -> bool {
        false
    }

    /// Lets a window that shows `project` read its Git state again. Without one: `false`, and the
    /// logic reads it itself.
    fn refresh_git(&mut self, _project: &Path) -> bool {
        false
    }

    /// The windows that show `project` open the chat.
    fn select_chat(&mut self, _project: &Path, _chat_id: &str) {}

    /// The windows that show the chat scroll to its end.
    fn pin_timeline(&mut self, _project: &Path, _chat_id: &str) {}

    /// The usage limit of `account` was lifted: what else waits for it (Creso Pilot) goes on.
    fn limit_lifted(&mut self, _account: &LimitResetAccount, _lift: LimitLift) {}

    /// The program itself, for the callbacks it left with the logic. Without an editor: none.
    fn program(&mut self) -> Option<&mut dyn Any> {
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
    let mut mcp = cx.attach_mcp(spec, project, run_cwd, chat_id);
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
