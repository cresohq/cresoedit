//! What the registry does with an agent, played by the test ([`ScriptedAgents`]): the commands it
//! sends, the state the views read, and the chats it saves. Timers run on the test's own clock, and
//! chats are saved in a temporary folder.

mod delegated;
mod files;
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
    ConfigOption, LocalSessionId, ProviderId,
};
use creso_kit::{App, AppContext as _, TestAppContext, WindowId};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::coalesced_writer::CoalescedWriter;

use crate::agent_panel::AgentSessionState;
use crate::agent_registry::account_switch::AccountSwitchOutcome;
use crate::agent_registry::{
    AgentRegistry, ChatStart, SharedCliState, TurnEnd, UnattendedChat, normalize_workspace_path,
};

type TestResult = Result<(), Box<dyn Error>>;

const WINDOW: u64 = 1;

/// One run of the app with one open project.
struct Stage {
    cx: TestAppContext,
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
        let cx = TestAppContext::single();
        let project = normalize_workspace_path(&folder.path().join("project"));
        let (hub, agents) = AgentHub::scripted();
        let stage = Self {
            cx,
            agents,
            project,
            folder,
        };
        stage.cx.update(|cx| {
            let (writer, _never_saved) = CoalescedWriter::new(drop::<AgentProfilesConfig>);
            cx.set_global(SharedAgentProfiles::new(profiles, writer));
            AgentRegistry::init_with(hub, stage.store_dir(), &[], cx);
        });
        stage.open_window();
        stage
    }

    /// Quits the app and starts it again with the same files.
    fn restart(self) -> Self {
        self.run(AgentRegistry::shutdown_all);
        self.settle();
        let profiles = self.profiles();
        Self::open(self.folder, profiles)
    }

    fn store_dir(&self) -> PathBuf {
        self.folder.path().join("chats")
    }

    fn open_window(&self) {
        self.cx.update(|cx| {
            let panel = cx.new(|_| ()).downgrade().into();
            AgentRegistry::attach_window(&self.project, WindowId::from(WINDOW), panel, cx);
        });
        self.settle();
    }

    fn close_window(&self) {
        self.cx.update(|cx| {
            AgentRegistry::detach_window(&self.project, WindowId::from(WINDOW), cx);
        });
        self.settle();
    }

    /// Runs `f` with the context the functions of the registry take.
    fn run<R>(&self, f: impl FnOnce(&mut App) -> R) -> R {
        self.cx.update(f)
    }

    fn registry<R>(&self, read: impl FnOnce(&AgentRegistry) -> R) -> R {
        self.cx.update(|cx| read(cx.global::<AgentRegistry>()))
    }

    fn profiles(&self) -> AgentProfilesConfig {
        self.cx
            .update(|cx| cx.global::<SharedAgentProfiles>().config.clone())
    }

    /// The wall clock the registry reads.
    fn wall_time(&self) -> SystemTime {
        self.run(|_| SystemTime::now())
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
        self.cx.update(|cx| {
            SharedCliState::init(cx);
            let cli = cx.global_mut::<SharedCliState>();
            cli.cli_statuses.insert(provider, status);
        });
        Ok(())
    }

    /// Runs everything that is ready, without letting time pass.
    fn settle(&self) {
        self.cx.run_until_parked();
    }

    fn pass(&self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.settle();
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
        self.run(|cx| AgentRegistry::with_session_mut(&self.project, id, true, cx, change))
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

fn connected(local_id: LocalSessionId) -> AgentEvent {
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

fn saved_chats(stage: &Stage) -> creso_agents::WorkspaceChatStore {
    creso_agents::WorkspaceChatStore::load_from(&stage.store_dir(), &stage.project)
}

/// Everything in the store folder, to see that nothing touched it.
fn store_files(stage: &Stage) -> Result<BTreeMap<PathBuf, Vec<u8>>, Box<dyn Error>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![stage.store_dir()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(path)?);
            }
        }
    }
    Ok(files)
}
