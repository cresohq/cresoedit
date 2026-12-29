use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use creso_agents::hub::{ScriptedAgents, SessionCommand};
use creso_agents::{
    AgentCommand, AgentEvent, AgentHub, AgentProfilesConfig, ProviderId,
    format_prompt_with_attachments,
};
use creso_chats_client::protocol::{ChatSettings, EditorChange};
use creso_remote::{
    FileMention, RemoteCommand, Reply, SchedulePromptRequest, SendPromptError, SkillMention,
    workspace_id_for_path,
};

use super::super::{ChatFolders, ChatStart, normalize_workspace_path};
use super::*;
use crate::clients::{self, ClientId};
use crate::testing::TestHost;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// A chat of a scripted agent in an open project, with the skill `review`.
struct Desk {
    host: TestHost,
    agents: ScriptedAgents,
    project: PathBuf,
    editor: ClientId,
    chat: u64,
    _folder: tempfile::TempDir,
}

fn settings(file_mentions: bool) -> TestResult<ChatSettings> {
    let mut skills = PromptSkills::default();
    skills.save("review", "\n  Look twice.\nThen report.".into(), None)?;
    Ok(ChatSettings {
        file_mentions,
        skills,
        ..ChatSettings::default()
    })
}

impl Desk {
    fn new() -> TestResult<Self> {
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
        let desk = Self {
            host,
            agents,
            project,
            editor,
            chat,
            _folder: folder,
        };
        desk.set(settings(true)?);
        Ok(desk)
    }

    fn set(&self, settings: ChatSettings) {
        let change = vec![EditorChange::Settings(settings)];
        self.host
            .update(|cx| cx.editor_changed(self.editor, change));
        self.host.run_until_parked();
    }

    fn say(&self, event: AgentEvent) -> TestResult {
        self.agents.send(event)?;
        self.host.run_until_parked();
        Ok(())
    }

    fn connect(&self) -> TestResult {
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

    fn end_turn(&self) -> TestResult {
        self.say(AgentEvent::TurnCompleted {
            local_id: self.chat,
            stop_reason: Some("end_turn".into()),
        })
    }

    fn chat_id(&self) -> TestResult<String> {
        self.host.update(|cx| {
            let project = cx.global::<AgentRegistry>().workspace(&self.project);
            let chat = project.and_then(|project| project.session(self.chat));
            Ok(chat.ok_or("no chat")?.chat_id.clone())
        })
    }

    fn command(&self, command: RemoteCommand) {
        self.host
            .update(|cx| AgentRegistry::handle_remote_command(command, cx));
        self.host.run_until_parked();
    }

    /// Sends a message like the server of the phones does.
    fn send(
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
    fn read_by_agent(&self) -> Vec<String> {
        let commands = self.agents.commands(self.chat).into_iter();
        let prompts = commands.filter_map(|command| match command {
            SessionCommand::SendPrompt {
                prompt,
                attachments,
            } => Some(format_prompt_with_attachments(&prompt, &attachments)),
            _ => None,
        });
        prompts.collect()
    }
}

fn picked() -> PromptMentions {
    PromptMentions {
        files: vec![FileMention {
            path: "src/main.rs".into(),
            text: "@main.rs".into(),
        }],
        skills: vec![SkillMention {
            name: "review".into(),
            text: "/review".into(),
        }],
    }
}

#[test]
fn files_and_skills_reach_the_agent_at_once_from_the_queue_and_when_planned() -> TestResult {
    let mut desk = Desk::new()?;
    desk.connect()?;
    let file = desk.project.join("src/main.rs");
    let wanted = |rest: &str| format!("\n  Look twice.\nThen report. `{}`{rest}", file.display());
    assert_eq!(desk.send(" /review @main.rs now ", picked())?, Ok(()));
    assert_eq!(desk.read_by_agent(), [wanted(" now")]);

    // The agent works: the next one waits.
    assert_eq!(desk.send("/review @main.rs then", picked())?, Ok(()));
    assert_eq!(desk.read_by_agent(), [] as [&str; 0]);
    desk.end_turn()?;
    assert_eq!(desk.read_by_agent(), [wanted(" then")]);
    desk.end_turn()?;

    let send_at = desk.host.update(|cx| cx.time()) + Duration::from_secs(60);
    let (reply, answer) = Reply::new();
    desk.command(RemoteCommand::SchedulePrompt {
        workspace_id: workspace_id_for_path(&desk.project),
        chat_id: desk.chat_id()?,
        request: SchedulePromptRequest {
            text: "/review @main.rs later".into(),
            send_at_secs: send_at.duration_since(UNIX_EPOCH)?.as_secs(),
            mentions: picked(),
        },
        reply,
    });
    assert_eq!(answer.try_recv()?, Ok(()));
    assert_eq!(desk.read_by_agent(), [] as [&str; 0]);
    // Meanwhile the idle chat gives its agent back and connects again for the message.
    desk.host.advance_clock(Duration::from_secs(61));
    desk.host.run_until_parked();
    let chat = desk.host.update(|cx| {
        let project = cx.global::<AgentRegistry>().workspace(&desk.project);
        project.and_then(|project| project.sessions.first().map(|chat| chat.local_id))
    });
    desk.chat = chat.ok_or("no chat")?;
    desk.connect()?;
    assert_eq!(desk.read_by_agent(), [wanted(" later")]);
    Ok(())
}

#[test]
fn a_message_with_something_that_is_gone_is_refused() -> TestResult {
    let desk = Desk::new()?;
    desk.connect()?;
    let mut mentions = picked();
    for skill in &mut mentions.skills {
        skill.name = "gone".into();
    }
    let gone = SendPromptError::Mention(MentionError::Skill("gone".into()));
    assert_eq!(desk.send("/gone", mentions.clone())?, Err(gone));
    mentions = picked();
    for file in &mut mentions.files {
        file.path = "../key".into();
    }
    let outside = SendPromptError::Mention(MentionError::File("../key".into()));
    assert_eq!(desk.send("@key", mentions)?, Err(outside));
    desk.set(settings(false)?);
    let off = SendPromptError::Mention(MentionError::FilesOff);
    assert_eq!(desk.send("@main.rs", picked())?, Err(off));
    assert_eq!(desk.read_by_agent(), [] as [&str; 0]);
    Ok(())
}

#[test]
fn the_phone_hears_the_commands_of_the_agent_and_the_skills_without_an_editor() -> TestResult {
    let desk = Desk::new()?;
    desk.connect()?;
    desk.say(AgentEvent::CommandsUpdated {
        local_id: desk.chat,
        commands: [AgentCommand {
            name: "compact".into(),
            description: "Shorten".into(),
            input_hint: None,
        }]
        .into(),
    })?;
    desk.host.update(|cx| clients::disconnect(desk.editor, cx));
    let ask = |chat_id: String| {
        let (reply, answer) = Reply::new();
        desk.command(RemoteCommand::ListPromptCommands {
            workspace_id: workspace_id_for_path(&desk.project),
            chat_id,
            reply,
        });
        answer.try_recv()
    };
    let offered = ask(desk.chat_id()?)?;
    let names = offered.commands.iter().map(|command| &*command.name);
    assert_eq!(names.collect::<Vec<_>>(), ["compact"]);
    let review = PromptSkillDto {
        name: "review".into(),
        description: "Look twice.".into(),
    };
    assert_eq!(offered.skills, [review]);
    assert!(ask("gone".into()).is_err());
    Ok(())
}
