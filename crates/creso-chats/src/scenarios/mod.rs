//! What the registry does with an agent, played by the test ([`ScriptedAgents`]): the commands it
//! sends, the state the views read, and the chats it saves. Timers run on the test's own clock, and
//! chats are saved in a temporary folder.

mod delegated;
mod delivery;
mod files;
mod going_on;
mod plan_reasons;
mod questions;
mod switches;
mod turns;
mod waits;

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use creso_agents::hub::{ScriptedAgents, SessionCommand};
use creso_agents::{
    AgentEvent, AgentHub, AgentProfilesConfig, AgentRunState, ChatMessageRole, CliStatus,
    ConfigOption, LocalSessionId, ProviderId, StoredChat,
};
use serde_json::{Value, json};

use creso_chats::agent_panel::state::AgentSessionState;
use creso_chats::agent_registry::AgentRegistry as Registry;
use creso_chats::agent_registry::account_switch::AccountSwitchOutcome;
use creso_chats::agent_registry::{
    ChatFolders, ChatStart, SharedCliState, TurnEnd, UnattendedChat, normalize_workspace_path,
};

use super::scenario_driver::{AgentRegistry, Driver};
use creso_chats::context::Cx;

type TestResult = Result<(), Box<dyn Error>>;

const WINDOW: u64 = 1;

/// One run of the app with one open project.
struct Stage {
    program: Driver,
    agents: ScriptedAgents,
    project: PathBuf,
    folder: tempfile::TempDir,
}

impl Stage {
    fn new() -> Result<Self, Box<dyn Error>> {
        Self::with_profiles(|_, _| Ok(()))
    }

    /// Starts the app with profiles changed by `adapt`, which also gets a folder for accounts.
    fn with_profiles(
        adapt: impl FnOnce(&mut AgentProfilesConfig, &Path) -> TestResult,
    ) -> Result<Self, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        std::fs::create_dir_all(folder.path().join("project"))?;
        let mut profiles = AgentProfilesConfig::default();
        // Never started: only a path that counts as an installed CLI.
        let binary = std::env::current_exe()?;
        for provider in [ProviderId::Claude, ProviderId::Codex, ProviderId::Cursor] {
            profiles.custom_binaries.insert(provider, binary.clone());
        }
        adapt(&mut profiles, folder.path())?;
        Ok(Self::open(folder, profiles))
    }

    fn open(folder: tempfile::TempDir, profiles: AgentProfilesConfig) -> Self {
        let program = Driver::new(profiles);
        // The app saves the resolved path. The project itself may be missing, so its parent is
        // resolved: on macOS the temporary folder is behind a symlink.
        let project = normalize_workspace_path(folder.path()).join("project");
        let (hub, agents) = AgentHub::scripted();
        let stage = Self {
            program,
            agents,
            project,
            folder,
        };
        stage.run(|cx| AgentRegistry::init_with(hub, stage.folders(), &[], cx));
        stage.open_window();
        stage
    }

    /// Quits the app and starts it again with the same files.
    fn restart(self) -> Self {
        self.run(AgentRegistry::shutdown_all);
        self.settle();
        let profiles = self.profiles();
        // Only one program at a time may write the chats.
        drop(self.program);
        Self::open(self.folder, profiles)
    }

    /// Ends the app without a chance to save anything and starts it again.
    fn crash(self) -> Self {
        let profiles = self.profiles();
        drop(self.program);
        Self::open(self.folder, profiles)
    }

    fn folders(&self) -> ChatFolders {
        ChatFolders::inside(self.folder.path())
    }

    fn store_dir(&self) -> PathBuf {
        self.folders().chats
    }

    fn open_window(&self) {
        self.run(|cx| AgentRegistry::attach_window(&self.project, WINDOW, cx));
        self.settle();
    }

    fn close_window(&self) {
        self.run(|cx| AgentRegistry::detach_window(&self.project, WINDOW, cx));
        self.settle();
    }

    /// Runs `f` with the context the functions of the registry take.
    fn run<R>(&self, f: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        self.program.run(f)
    }

    fn registry<R>(&self, read: impl FnOnce(&Registry) -> R) -> R {
        self.run(|cx| read(cx.global::<Registry>()))
    }

    fn profiles(&self) -> AgentProfilesConfig {
        self.run(|cx| cx.profiles().cloned().unwrap_or_default())
    }

    /// The wall clock the registry reads.
    fn wall_time(&self) -> SystemTime {
        self.run(|cx| cx.time())
    }

    /// Makes the CLI of `provider` known as installed.
    fn install(&self, provider: ProviderId) -> TestResult {
        let status = CliStatus {
            provider,
            binary_path: Some(std::env::current_exe()?),
            version: None,
            latest_version: None,
            update_available: None,
            install_method: None,
            healthy: true,
            detail: None,
        };
        self.run(|cx| {
            SharedCliState::init(cx);
            let cli = cx.global_mut::<SharedCliState>();
            cli.cli_statuses.insert(provider, status);
        });
        Ok(())
    }

    /// Runs everything that is ready, without letting time pass.
    fn settle(&self) {
        self.program.settle();
    }

    fn pass(&self, time: Duration) {
        self.program.pass(time);
    }

    fn say(&self, event: AgentEvent) -> TestResult {
        self.agents.send(event)?;
        self.settle();
        Ok(())
    }

    /// Starts a chat with `prompt` and returns its session.
    fn start(&self, provider: ProviderId, prompt: Option<&str>) -> Result<u64, Box<dyn Error>> {
        let created = self.run(|cx| {
            let start = ChatStart::default();
            AgentRegistry::create_chat(&self.project, provider, None, start, prompt, None, cx)
        });
        self.settle();
        Ok(created.map_err(|err| format!("{err:?}"))?.local_id)
    }

    /// Starts a chat whose agent is connected and answers `prompt`.
    fn working(&self, provider: ProviderId, prompt: &str) -> Result<u64, Box<dyn Error>> {
        let id = self.start(provider, Some(prompt))?;
        self.say(connected(id))?;
        assert_eq!(prompts(&self.agents.commands(id)), [prompt]);
        Ok(id)
    }

    /// Starts a chat with one finished turn. Its agent is still running.
    fn idle(&self, provider: ProviderId) -> Result<u64, Box<dyn Error>> {
        let id = self.working(provider, "first")?;
        self.say(text(id, "done"))?;
        self.say(finished(id))?;
        Ok(id)
    }

    fn chat<R>(
        &self,
        id: LocalSessionId,
        read: impl FnOnce(&AgentSessionState) -> R,
    ) -> Result<R, Box<dyn Error>> {
        self.registry(|registry| {
            registry
                .workspace(&self.project)
                .and_then(|project| project.session(id))
                .map(read)
                .ok_or_else(|| format!("no chat {id}").into())
        })
    }

    fn edit(&self, id: LocalSessionId, change: impl FnOnce(&mut AgentSessionState)) -> TestResult {
        self.run(|cx| AgentRegistry::with_session_mut(&self.project, id, cx, change))
            .ok_or_else(|| format!("no chat {id}").into())
    }

    /// The only chat of the project.
    fn only_chat(&self) -> Result<LocalSessionId, Box<dyn Error>> {
        self.registry(|registry| {
            let chats = registry.workspace(&self.project).map(|rt| &rt.sessions);
            match chats.map(Vec::as_slice) {
                Some([chat]) => Ok(chat.local_id),
                other => Err(format!("not one chat: {:?}", other.map(<[_]>::len)).into()),
            }
        })
    }

    fn state(&self, id: LocalSessionId) -> Result<AgentRunState, Box<dyn Error>> {
        self.chat(id, |chat| chat.run_state)
    }

    /// Who said what in the chat.
    fn transcript(
        &self,
        id: LocalSessionId,
    ) -> Result<Vec<(ChatMessageRole, String)>, Box<dyn Error>> {
        self.chat(id, |chat| {
            chat.messages
                .iter()
                .map(|message| (message.role, message.text.clone()))
                .collect()
        })
    }

    fn texts(&self, id: LocalSessionId) -> Result<Vec<String>, Box<dyn Error>> {
        let transcript = self.transcript(id)?;
        Ok(transcript.into_iter().map(|(_, text)| text).collect())
    }

    fn queued(&self, id: LocalSessionId) -> Result<Vec<String>, Box<dyn Error>> {
        self.chat(id, |chat| {
            chat.prompt_queue
                .iter()
                .map(|item| item.text.clone())
                .collect()
        })
    }

    fn enqueue(&self, id: LocalSessionId, prompt: &str) -> Result<u64, Box<dyn Error>> {
        let mut queued = 0;
        self.edit(id, |chat| {
            queued = chat.prompt_queue.enqueue(prompt.to_owned(), Vec::new());
        })?;
        Ok(queued)
    }
}

pub(crate) fn connected(local_id: LocalSessionId) -> AgentEvent {
    connected_with(local_id, Vec::new())
}

fn connected_with(local_id: LocalSessionId, config_options: Vec<ConfigOption>) -> AgentEvent {
    AgentEvent::Connected {
        local_id,
        remote_session_id: format!("remote-{local_id}"),
        models: Vec::new(),
        config_options,
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: None,
    }
}

fn text(local_id: LocalSessionId, delta: &str) -> AgentEvent {
    AgentEvent::TextDelta {
        local_id,
        delta: delta.to_owned(),
    }
}

fn finished(local_id: LocalSessionId) -> AgentEvent {
    ended(local_id, "end_turn")
}

fn ended(local_id: LocalSessionId, reason: &str) -> AgentEvent {
    AgentEvent::TurnCompleted {
        local_id,
        stop_reason: Some(reason.to_owned()),
    }
}

/// The prompts among `commands`.
fn prompts(commands: &[SessionCommand]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|command| match command {
            SessionCommand::SendPrompt { prompt, .. } => Some(prompt.as_str()),
            _ => None,
        })
        .collect()
}

fn option(id: &str, category: &str, value: &str, choices: &[&str]) -> ConfigOption {
    let choice = |value: &&str| creso_agents::ConfigOptionChoice {
        value: (*value).to_owned(),
        label: (*value).to_owned(),
    };
    ConfigOption {
        id: id.to_owned(),
        category: Some(category.to_owned()),
        label: id.to_owned(),
        current_value: value.to_owned(),
        choices: choices.iter().map(choice).collect(),
    }
}

/// The chats on disk, while the app may have the folder open.
#[derive(Default)]
struct OnDisk {
    chats: Vec<StoredChat>,
    archived: Vec<StoredChat>,
    /// Messages noted as being sent.
    being_sent: Vec<u64>,
}

fn saved_chats(stage: &Stage) -> OnDisk {
    let mut found = OnDisk::default();
    for (path, bytes) in store_files(stage).unwrap_or_default() {
        let is_chat = path.starts_with(stage.store_dir().join("projects"));
        let text = String::from_utf8(bytes).unwrap_or_default();
        let Some((header, body)) = text.split_once('\n').filter(|_| is_chat) else {
            continue;
        };
        let read = || -> Result<(StoredChat, Vec<u64>), serde_json::Error> {
            let header: Value = serde_json::from_str(header)?;
            let body: Value = serde_json::from_str(body)?;
            let mut chat = header.get("chat").cloned().unwrap_or_default();
            for part in ["messages", "queue"] {
                if let (Some(chat), Some(value)) = (chat.as_object_mut(), body.get(part)) {
                    chat.insert(part.to_owned(), value.clone());
                }
            }
            let sent = header
                .get("being_sent")
                .cloned()
                .unwrap_or_else(|| json!([]));
            Ok((serde_json::from_value(chat)?, serde_json::from_value(sent)?))
        };
        // Files that are not chats, such as the counter, are left out.
        if let Ok((chat, sent)) = read() {
            found.being_sent.extend(sent);
            if chat.archived {
                found.archived.push(chat);
            } else {
                found.chats.push(chat);
            }
        }
    }
    found
}

/// Everything in the store folder, to see that nothing touched it.
fn store_files(stage: &Stage) -> Result<BTreeMap<PathBuf, Vec<u8>>, Box<dyn Error>> {
    files_in(&stage.store_dir())
}

/// Every file but the lock, which Windows lets nobody read.
fn files_in(folder: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>, Box<dyn Error>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.file_name().is_none_or(|name| name != "lock") {
                files.insert(path.clone(), std::fs::read(path)?);
            }
        }
    }
    Ok(files)
}
