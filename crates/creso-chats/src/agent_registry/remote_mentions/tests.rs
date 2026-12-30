use std::error::Error;
use std::time::{Duration, UNIX_EPOCH};

use creso_agents::{AgentCommand, AgentEvent};
use creso_chats_client::protocol::ChatSettings;
use creso_remote::{
    FileMention, RemoteCommand, Reply, SchedulePromptRequest, SendPromptError, SkillMention,
    workspace_id_for_path,
};

use super::*;
use crate::clients;
use crate::testing::desk::Desk;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

fn settings(file_mentions: bool) -> TestResult<ChatSettings> {
    let mut skills = PromptSkills::default();
    skills.save("review", "\n  Look twice.\nThen report.".into(), None)?;
    Ok(ChatSettings {
        file_mentions,
        skills,
        ..ChatSettings::default()
    })
}

fn desk() -> TestResult<Desk> {
    let desk = Desk::new()?;
    desk.set(settings(true)?);
    Ok(desk)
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
    let mut desk = desk()?;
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
    let desk = desk()?;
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
    let desk = desk()?;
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
