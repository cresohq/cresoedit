//! What an editor and the chat logic tell each other besides chats.
//!
//! The logic needs things only an editor knows: accounts, settings, environments, MCP servers,
//! connections to other computers. The editor sends all of it once ([`EditorState`]) and then
//! only the parts that changed. Nothing of it is saved, and what may hold a key is not logged.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use creso_agents::creso_mcp::ToolAccess;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::{AgentProfilesConfig, McpServer};
use creso_core::agent_delegation::AgentDelegationSettings;
use creso_history::ChatFileChange;
use creso_ssh::SharedConnection;
use serde::{Deserialize, Serialize};

use super::{Batch, Env};
use crate::turns::TurnActivity;

/// The settings the logic follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent settings, one flag each"
)]
pub struct ChatSettings {
    pub planned_messages: bool,
    pub auto_update_clis: bool,
    pub continue_after_limit: bool,
    /// A chat that goes on with another agent brings the list of files it changed.
    pub handoff_files: bool,
    pub delegation: AgentDelegationSettings,
    /// Agents get a slightly lower CPU priority.
    pub lower_priority: bool,
    /// Projects that stay loaded for the Remote Companion.
    pub pinned: Vec<PathBuf>,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            planned_messages: true,
            auto_update_clis: true,
            continue_after_limit: true,
            handoff_files: true,
            delegation: AgentDelegationSettings::default(),
            lower_priority: false,
            pinned: Vec::new(),
        }
    }
}

/// The MCP server of the editor, for agents that run on the same computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorTools {
    pub executable: PathBuf,
    pub socket: PathBuf,
    /// The groups that are on; what a chat gets of them depends on the chat.
    pub access: ToolAccess,
    pub delegate_timeout_secs: u64,
}

/// An MCP server of the user or of an extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferedServer {
    /// The name the chat shows.
    pub label: String,
    pub server: McpServer,
}

/// The MCP servers new sessions of a project get, except the editor's own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferedServers {
    pub servers: Vec<OfferedServer>,
    /// Differs when a session has to start again to get them: without and with the read-only
    /// tools of the editor.
    pub fingerprints: (u64, u64),
}

/// Everything an editor tells the logic about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorState {
    pub profiles: Option<Arc<AgentProfilesConfig>>,
    pub settings: ChatSettings,
    /// The environment the editor itself runs in.
    pub environment: Env,
    /// What the active environments of projects add for agents, by project.
    pub environments: BTreeMap<PathBuf, Env>,
    pub tools: Option<EditorTools>,
    /// The servers for every project that is not in `project_servers`.
    pub servers: OfferedServers,
    pub project_servers: BTreeMap<PathBuf, OfferedServers>,
    /// The folder that is being renamed, under its old and its new name.
    pub moving: Option<(PathBuf, PathBuf)>,
    /// Open connections to other computers.
    pub hosts: Vec<SharedConnection>,
}

/// A part of the [`EditorState`] that changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorChange {
    /// With a number that counts up: [`ForEditor::SaveProfiles`] names it.
    Profiles(u64, Option<Arc<AgentProfilesConfig>>),
    Settings(ChatSettings),
    Environment(Env),
    /// The environment of one project; `None` when it has none any more.
    ProjectEnvironment(PathBuf, Option<Env>),
    Tools(Option<EditorTools>),
    Servers(OfferedServers),
    ProjectServers(PathBuf, Option<OfferedServers>),
    Moving(Option<(PathBuf, PathBuf)>),
    Hosts(Vec<SharedConnection>),
}

impl EditorState {
    /// What differs in `newer`. Empty when nothing does. The caller numbers the profiles.
    #[must_use]
    pub fn changes(&self, newer: &Self) -> Vec<EditorChange> {
        let mut changes = Vec::new();
        if self.settings != newer.settings {
            changes.push(EditorChange::Settings(newer.settings.clone()));
        }
        if self.profiles != newer.profiles {
            changes.push(EditorChange::Profiles(0, newer.profiles.clone()));
        }
        if self.environment != newer.environment {
            changes.push(EditorChange::Environment(newer.environment.clone()));
        }
        let environments = differences(&self.environments, &newer.environments);
        changes.extend(environments.map(|(path, env)| EditorChange::ProjectEnvironment(path, env)));
        if self.tools != newer.tools {
            changes.push(EditorChange::Tools(newer.tools.clone()));
        }
        if self.servers != newer.servers {
            changes.push(EditorChange::Servers(newer.servers.clone()));
        }
        let servers = differences(&self.project_servers, &newer.project_servers);
        changes.extend(servers.map(|(path, servers)| EditorChange::ProjectServers(path, servers)));
        if self.moving != newer.moving {
            changes.push(EditorChange::Moving(newer.moving.clone()));
        }
        if self.hosts != newer.hosts {
            changes.push(EditorChange::Hosts(newer.hosts.clone()));
        }
        changes
    }

    /// Takes `change` over.
    pub fn apply(&mut self, change: EditorChange) {
        match change {
            EditorChange::Profiles(_, profiles) => self.profiles = profiles,
            EditorChange::Settings(settings) => self.settings = settings,
            EditorChange::Environment(environment) => self.environment = environment,
            EditorChange::ProjectEnvironment(path, env) => put(&mut self.environments, path, env),
            EditorChange::Tools(tools) => self.tools = tools,
            EditorChange::Servers(servers) => self.servers = servers,
            EditorChange::ProjectServers(path, servers) => {
                put(&mut self.project_servers, path, servers);
            }
            EditorChange::Moving(moving) => self.moving = moving,
            EditorChange::Hosts(hosts) => self.hosts = hosts,
        }
    }
}

fn differences<'a, T: Clone + PartialEq>(
    old: &'a BTreeMap<PathBuf, T>,
    new: &'a BTreeMap<PathBuf, T>,
) -> impl Iterator<Item = (PathBuf, Option<T>)> + 'a {
    let gone = old.keys().filter(|path| !new.contains_key(*path));
    let gone = gone.map(|path| (path.clone(), None));
    let changed = new
        .iter()
        .filter(|(path, value)| old.get(*path) != Some(value));
    gone.chain(changed.map(|(path, value)| (path.clone(), Some(value.clone()))))
}

fn put<T>(map: &mut BTreeMap<PathBuf, T>, path: PathBuf, value: Option<T>) {
    match value {
        Some(value) => map.insert(path, value),
        None => map.remove(&path),
    };
}

/// The secret an agent shows the MCP server of the editor. Logs do not show it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct McpToken(pub String);

impl fmt::Debug for McpToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("McpToken(hidden)")
    }
}

/// What the logic says to a client.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromLogic {
    /// What changed in the chats.
    Changes(Batch),
    /// Something only an editor does.
    Editor(ForEditor),
}

/// What an editor does for the logic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForEditor {
    /// Save the accounts and preferences. They come from the profiles the editor sent with the
    /// number `based_on`: what the user changed since then stays.
    SaveProfiles {
        based_on: u64,
        profiles: Arc<AgentProfilesConfig>,
    },
    /// The agent of a chat may use the MCP server with this token.
    AllowTools {
        token: McpToken,
        caller: CallerIdentity,
    },
    /// The agent of a chat is gone, and its access with it.
    RevokeTools { project: PathBuf, chat_id: String },
    /// A turn changed files or ended, for the local history.
    TurnActivity {
        project: PathBuf,
        activity: TurnActivity,
    },
    /// Answer with [`super::ToLogic::Answer`].
    Ask { number: u64, question: Question },
}

/// Something the logic asks an editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Question {
    /// Create the folder a chat ran in again.
    RestoreFolder {
        project: PathBuf,
        folder: PathBuf,
        title: String,
    },
    /// Which files did the turns of a chat change?
    ChangedFiles { project: PathBuf, chat_id: String },
}

/// What an editor answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorAnswer {
    /// Whether the folder is there again, or why not.
    Restored(Result<(), String>),
    ChangedFiles(Vec<ChatFileChange>),
}
