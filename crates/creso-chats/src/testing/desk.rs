use std::error::Error;
use std::path::PathBuf;

use creso_agents::hub::{ScriptedAgents, SessionCommand};
use creso_agents::{
    AgentEvent, AgentHub, AgentProfilesConfig, ProviderId, format_prompt_with_attachments,
};
use creso_chats_client::protocol::{ChatSettings, EditorChange};
use creso_remote::{PromptMentions, RemoteCommand, Reply, SendPromptError, workspace_id_for_path};

use super::TestHost;
use crate::agent_registry::{AgentRegistry, ChatFolders, ChatStart, normalize_workspace_path};
use crate::clients::{self, ClientId};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// A chat of a scripted agent in an open project, and what a phone does with it.
pub(crate) struct Desk {
    pub(crate) host: TestHost,
    pub(crate) agents: ScriptedAgents,
    pub(crate) project: PathBuf,
    pub(crate) editor: ClientId,
    pub(crate) chat: u64,
    _folder: tempfile::TempDir,
}

impl Desk {
    pub(crate) fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        std::fs::create_dir(folder.path().join("project"))?;
        let project = normalize_workspace_path(folder.path()).join("project");
        let mut profiles = AgentProfilesConfig::default();
        let binary = std::env::current_exe()?;
        profiles.custom_binaries.insert(ProviderId::Claude, binary);
        let host = TestHost::with_profiles(Some(profiles));
        let (hub, agents) = AgentHub::scripted();
        let editor = host.update(|cx| {
            AgentRegistry::init_with(hub, ChatFolders::inside(folder.path()), &[], cx);
            AgentRegistry::attach_window(&project, 1, cx);
            clients::connect(cx)
        });
        host.run_until_parked();
        let created = host.update(|cx| {
            let start = ChatStart::default();
            AgentRegistry::create_chat(&project, ProviderId::Claude, None, start, None, None, cx)
        });
        let chat = created.map_err(|err| format!("{err:?}"))?.local_id;
        Ok(Self {
            host,
            agents,
            project,
            editor,
            chat,
            _folder: folder,
        })
    }

    pub(crate) fn set(&self, settings: ChatSettings) {
        let change = vec![EditorChange::Settings(settings)];
        self.host
            .update(|cx| cx.editor_changed(self.editor, change));
        self.host.run_until_parked();
    }

    pub(crate) fn say(&self, event: AgentEvent) -> TestResult {
        self.agents.send(event)?;
        self.host.run_until_parked();
        Ok(())
    }

    pub(crate) fn connect(&self) -> TestResult {
        self.say(AgentEvent::Connected {
            local_id: self.chat,
            remote_session_id: "remote".into(),
            models: Vec::new(),
            config_options: Vec::new(),
            account_label: None,
            supports_images: true,
            supports_steering: true,
            resume_failed: None,
        })
    }

    pub(crate) fn end_turn(&self) -> TestResult {
        self.say(AgentEvent::TurnCompleted {
            local_id: self.chat,
            stop_reason: Some("end_turn".into()),
        })
    }

    pub(crate) fn chat_id(&self) -> TestResult<String> {
        self.host.update(|cx| {
            let project = cx.global::<AgentRegistry>().workspace(&self.project);
            let chat = project.and_then(|project| project.session(self.chat));
            Ok(chat.ok_or("no chat")?.chat_id.clone())
        })
    }

    pub(crate) fn command(&self, command: RemoteCommand) {
        self.host
            .update(|cx| AgentRegistry::handle_remote_command(command, cx));
        self.host.run_until_parked();
    }

    /// Sends a message like the server of the phones does.
    pub(crate) fn send(
        &self,
        prompt: &str,
        mentions: PromptMentions,
    ) -> TestResult<Result<(), SendPromptError>> {
        let (reply, answer) = Reply::new();
        self.command(RemoteCommand::SendPrompt {
            workspace_id: workspace_id_for_path(&self.project),
            chat_id: self.chat_id()?,
            prompt: prompt.into(),
            images: Vec::new(),
            mentions,
            reply: Some(reply),
        });
        Ok(answer.try_recv()?)
    }

    /// What the agent reads of the messages it got since the last call.
    pub(crate) fn read_by_agent(&self) -> Vec<String> {
        let commands = self.agents.commands(self.chat).into_iter();
        let prompts = commands.filter_map(|command| match command {
            SessionCommand::SendPrompt {
                prompt,
                attachments,
            }
            | SessionCommand::SteerPrompt {
                prompt,
                attachments,
                ..
            } => Some(format_prompt_with_attachments(&prompt, &attachments)),
            _ => None,
        });
        prompts.collect()
    }
}
