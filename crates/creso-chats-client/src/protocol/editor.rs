//! What an editor and the chat logic tell each other besides chats.
//!
//! The logic needs things only an editor knows: accounts, settings, environments, MCP servers,
//! connections to other computers. The editor sends all of it once ([`EditorState`]) and then
//! only the parts that changed. Nothing of it is saved, and what may hold a key is not logged.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use creso_agents::creso_mcp::ToolAccess;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::{AgentProfilesConfig, McpServer};
use creso_core::agent_delegation::AgentDelegationSettings;
use creso_core::keep_awake::KeepAwakeMode;
use creso_core::prompt_skills::PromptSkills;
use creso_core::{LocalHistorySettings, RemoteAccessConfig};
use creso_history::ChatFileChange;
use creso_remote::{
    EditorCall, GitOverviewDto, PhoneSays, PilotStatusDto, RoutineDto, SetupProposalDto,
};
use creso_ssh::SharedConnection;
use serde::{Deserialize, Serialize};

use super::{Batch, Env, PhoneLook};
use crate::turns::TurnActivity;
use crate::words::ChatError;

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
    /// Whether and how much the local history keeps.
    pub history: LocalHistorySettings,
    /// Agents get a slightly lower CPU priority.
    pub lower_priority: bool,
    /// The tools of CresoEdit agents may use, as far as their chat allows them.
    pub tools: ToolAccess,
    /// The Remote Companion, which the logic serves.
    pub remote: RemoteAccessConfig,
    /// Phones may have replies read aloud.
    pub read_aloud: bool,
    /// When the computer stays awake.
    pub keep_awake: KeepAwakeMode,
    /// The system shows when an agent waits for an answer and no program is open.
    pub notify_questions: bool,
    /// Files can be picked for a message.
    pub file_mentions: bool,
    /// Agents that support it may suggest the next message after a finished turn.
    pub prompt_suggestions: bool,
    /// The skills of the user, for messages from a phone.
    pub skills: PromptSkills,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            planned_messages: true,
            auto_update_clis: true,
            continue_after_limit: true,
            handoff_files: true,
            delegation: AgentDelegationSettings::default(),
            history: LocalHistorySettings::default(),
            lower_priority: false,
            tools: ToolAccess::default(),
            remote: RemoteAccessConfig::default(),
            read_aloud: false,
            keep_awake: KeepAwakeMode::default(),
            notify_questions: true,
            file_mentions: true,
            prompt_suggestions: false,
            skills: PromptSkills::default(),
        }
    }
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
#[serde(default)]
pub struct EditorState {
    pub profiles: Option<Arc<AgentProfilesConfig>>,
    pub settings: ChatSettings,
    /// The environment the editor itself runs in.
    pub environment: Env,
    /// What the active environments of projects add for agents, by project.
    pub environments: BTreeMap<PathBuf, Env>,
    /// The servers for every project that is not in `project_servers`.
    pub servers: OfferedServers,
    pub project_servers: BTreeMap<PathBuf, OfferedServers>,
    /// The folder that is being renamed, under its old and its new name.
    pub moving: Option<(PathBuf, PathBuf)>,
    /// Open connections to other computers.
    pub hosts: Vec<SharedConnection>,
    pub look: PhoneLook,
    /// What only the editor does, for the phones that show it, by project.
    pub pilots: BTreeMap<PathBuf, Arc<PilotStatusDto>>,
    pub routines: BTreeMap<PathBuf, Arc<Vec<RoutineDto>>>,
    /// The Git state of the projects its windows show.
    pub git: BTreeMap<PathBuf, Arc<GitOverviewDto>>,
    /// It runs without a window, as on macOS after the last one was closed.
    pub windowless: bool,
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
    Servers(OfferedServers),
    ProjectServers(PathBuf, Option<OfferedServers>),
    Moving(Option<(PathBuf, PathBuf)>),
    Hosts(Vec<SharedConnection>),
    Look(PhoneLook),
    /// `None`: not shown any more.
    Pilot(PathBuf, Option<Arc<PilotStatusDto>>),
    Routines(PathBuf, Option<Arc<Vec<RoutineDto>>>),
    Git(PathBuf, Option<Arc<GitOverviewDto>>),
    Windowless(bool),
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
        if self.look != newer.look {
            changes.push(EditorChange::Look(newer.look.clone()));
        }
        let pilots = differences(&self.pilots, &newer.pilots);
        changes.extend(pilots.map(|(path, pilot)| EditorChange::Pilot(path, pilot)));
        let routines = differences(&self.routines, &newer.routines);
        changes.extend(routines.map(|(path, list)| EditorChange::Routines(path, list)));
        let git = differences(&self.git, &newer.git);
        changes.extend(git.map(|(path, git)| EditorChange::Git(path, git)));
        if self.windowless != newer.windowless {
            changes.push(EditorChange::Windowless(newer.windowless));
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
            EditorChange::Servers(servers) => self.servers = servers,
            EditorChange::ProjectServers(path, servers) => {
                put(&mut self.project_servers, path, servers);
            }
            EditorChange::Moving(moving) => self.moving = moving,
            EditorChange::Hosts(hosts) => self.hosts = hosts,
            EditorChange::Look(look) => self.look = look,
            EditorChange::Pilot(path, pilot) => put(&mut self.pilots, path, pilot),
            EditorChange::Routines(path, list) => put(&mut self.routines, path, list),
            EditorChange::Git(path, git) => put(&mut self.git, path, git),
            EditorChange::Windowless(windowless) => self.windowless = windowless,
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
    /// A turn changed files or ended, for the local history.
    TurnActivity {
        project: PathBuf,
        activity: TurnActivity,
    },
    /// Answer with [`super::ToLogic::Answer`].
    Ask {
        number: u64,
        question: Question,
    },
    /// Do this for a phone. What it says follows as [`Self::PhoneSays`], and the answers go back
    /// as [`super::ToLogic::Phone`].
    Phone {
        number: u64,
        call: EditorCall,
    },
    PhoneSays {
        number: u64,
        says: PhoneSays,
    },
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
    /// Which open files have changes that are not saved?
    UnsavedFiles { project: PathBuf },
    /// Does the user have this chat open in the active window?
    Watched { project: PathBuf, chat_id: String },
    /// An agent calls a tool that needs an editor.
    Tool {
        caller: CallerIdentity,
        tool: String,
        arguments: serde_json::Value,
    },
    /// Something about the changes of CresoEdit's setup that an agent proposed as `id`.
    Setup { id: String, ask: SetupQuestion },
}

/// The life of a proposal of setup changes in the editor that shows it. That editor also decides
/// which answer came first: a click in its dialog, or a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupQuestion {
    /// Check the changes and show them to the user.
    Show {
        caller: CallerIdentity,
        arguments: serde_json::Value,
    },
    /// Tell once the user decided.
    Decision,
    /// Tell once the changes are applied.
    Result,
    /// A phone answers: apply the changes at these positions, or with `None` reject all.
    Answer(Option<Vec<usize>>),
    /// The chat was stopped or closed: take the proposal back.
    Close,
}

/// What an editor answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorAnswer {
    /// Whether the folder is there again, or why not.
    Restored(Result<(), String>),
    ChangedFiles(Vec<ChatFileChange>),
    UnsavedFiles(BTreeSet<PathBuf>),
    Watched(bool),
    /// What the agent reads, or why its call failed.
    Tool(Result<String, String>),
    Setup(SetupAnswer),
}

/// What an editor answers to a [`SetupQuestion`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupAnswer {
    /// The user sees this.
    Shown(Arc<SetupProposalDto>),
    /// The changes cannot be proposed. The agent reads why.
    Refused(String),
    /// No window is open to show them in.
    NoWindow,
    /// The user applied or rejected them.
    Decided,
    /// They were taken back before anybody answered.
    Closed,
    /// The window closed before anybody answered.
    Gone,
    /// What the agent reads: what became of each change, or why its call failed.
    Result(Result<String, String>),
    /// Whether the answer of the phone counted.
    Taken(Result<(), ChatError>),
}
