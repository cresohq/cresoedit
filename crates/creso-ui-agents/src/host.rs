//! App services used by the agent session registry.

use std::collections::HashSet;
use std::path::Path;

use creso_agents::{CwdRestore, LocalSessionId, SessionLaunchSpec};
use creso_core::AppConfig;
use creso_history::ChatFileChange;
use creso_kit::{App, Global, Task};
use creso_remote::{PilotControl, RoutineAction, RoutineReply};

use crate::agent_registry::AgentRegistry;
use crate::agent_registry::desktop::DesktopUpdateBatch;
use crate::agent_registry::{EphemeralResult, TurnActivity};

type LaunchEnvironment = fn(&App, &Path, &[(String, String)]) -> Vec<(String, String)>;
type AttachMcp = fn(&mut SessionLaunchSpec, &Path, &Path, &str, &App) -> SessionMcp;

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

/// App-provided services for desktop windows, chat launches, and optional integrations.
#[derive(Debug, Clone, Copy)]
pub struct AgentHost {
    pub config: fn(&App) -> Option<&AppConfig>,
    pub launch_environment: LaunchEnvironment,
    pub attach_mcp: AttachMcp,
    pub revoke_chat: fn(&Path, &str, &App),
    pub restore_cwd: fn(&Path, &Path, &str, &App) -> Option<CwdRestore>,
    pub pilot_control: fn(&Path, PilotControl, &mut App),
    /// Reads, changes, or runs a routine for the Remote Companion.
    pub routine_action: fn(&Path, RoutineAction, RoutineReply, &mut App),
    pub sync_remote_workspaces: fn(bool, &mut App),
    pub record_turn_activity: fn(TurnActivity, &Path, &mut App),
    /// Files the turns of a chat changed, read from the local history in the background.
    pub chat_file_changes: fn(&Path, &str, &mut App) -> Task<Vec<ChatFileChange>>,
    pub notify_desktop_agents_batch: fn(&Path, DesktopUpdateBatch, &mut App),
    pub tick_desktop_clocks: fn(&mut App),
    /// Runs once a project's chat store has loaded, for the windows attached to it: fixes
    /// their chat selection and reruns an active chat search over the loaded chats.
    pub reconcile_window_selections: fn(&Path, &HashSet<u64>, Vec<String>, &mut App),
    pub cli_notice: fn(bool, &str, &mut App),
    pub notify_all_windows: fn(&mut App),
    pub ephemeral_result: fn(u64, LocalSessionId, EphemeralResult, &mut App),
    pub update_queue_edit: fn(&Path, &str, u64, QueueEdit, &mut App) -> bool,
    pub refresh_git: fn(&Path, &mut App) -> bool,
    pub select_chat: fn(&Path, &str, &mut App),
    pub pin_timeline: fn(&Path, &str, &mut App),
}

impl Global for AgentHost {}

impl AgentHost {
    /// Reads the app integration when installed.
    pub fn get(cx: &App) -> Option<Self> {
        cx.try_global::<Self>().copied()
    }
}

pub(crate) fn attach(
    spec: &mut SessionLaunchSpec,
    project: &Path,
    run_cwd: &Path,
    chat_id: &str,
    cx: &App,
) -> SessionMcp {
    let mut mcp = AgentHost::get(cx).map_or_else(SessionMcp::default, |host| {
        (host.attach_mcp)(spec, project, run_cwd, chat_id, cx)
    });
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

pub(crate) fn revoke_chat(project: &Path, chat_id: &str, cx: &App) {
    if let Some(host) = AgentHost::get(cx) {
        (host.revoke_chat)(project, chat_id, cx);
    }
}

pub(crate) fn chat_cwd_restore(
    project: &Path,
    run_cwd: &Path,
    chat_title: &str,
    cx: &App,
) -> Option<CwdRestore> {
    AgentHost::get(cx).and_then(|host| (host.restore_cwd)(project, run_cwd, chat_title, cx))
}

pub(crate) fn agent_launch_env(
    cx: &App,
    cwd: &Path,
    own: &[(String, String)],
) -> Vec<(String, String)> {
    AgentHost::get(cx).map_or_else(
        || own.to_vec(),
        |host| (host.launch_environment)(cx, cwd, own),
    )
}

pub(crate) fn config(cx: &App) -> Option<&AppConfig> {
    AgentHost::get(cx).and_then(|host| (host.config)(cx))
}
