use std::error::Error;

use creso_agents::AgentEvent;
use creso_chats_client::protocol::ChatSettings;
use creso_remote::{
    LiveCaller, LiveClientMessage, LiveFrame, LiveStart, PromptMentions, RemoteCommand,
    workspace_id_for_path,
};

use super::Phone;
use crate::agent_registry::AgentRegistry;
use crate::testing::desk::Desk;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// A phone in a call. Dropping `says` ends it.
struct InCall {
    says: async_channel::Sender<LiveClientMessage>,
    _hears: async_channel::Receiver<LiveFrame>,
}

fn call(desk: &Desk, chat_id: &str) -> InCall {
    let (says, incoming) = async_channel::unbounded();
    let (outgoing, hears) = async_channel::unbounded();
    let start = LiveStart {
        workspace_id: Some(workspace_id_for_path(&desk.project)),
        chat_id: Some(chat_id.into()),
        language: "de-DE".into(),
        ..LiveStart::default()
    };
    let caller = LiveCaller {
        device_id: "phone".into(),
        start,
        incoming,
        outgoing,
    };
    desk.host
        .update(|cx| Phone::hear(RemoteCommand::OpenLiveCall(caller), cx));
    desk.host.run_until_parked();
    InCall {
        says,
        _hears: hears,
    }
}

fn start(desk: &Desk) {
    let started = creso_remote::LiveServerMessage::Started {
        call_id: "call".into(),
        agent: "Claude".into(),
        voice: "Serena".into(),
        voices: Vec::new(),
        takes_sound: false,
    };
    desk.host.update(|cx| {
        let number = cx.global::<Phone>().last_call;
        Phone::editor_says(
            desk.editor,
            number,
            creso_remote::EditorSays::Live(started),
            cx,
        );
    });
}

fn desk() -> TestResult<Desk> {
    let desk = Desk::new()?;
    // Only an editor that said something takes calls.
    desk.set(ChatSettings::default());
    desk.host.update(|cx| Phone::init(|_| None, cx));
    desk.connect()?;
    Ok(desk)
}

/// Sends `prompt` and returns what the agent got.
fn told(desk: &Desk, prompt: &str) -> TestResult<String> {
    let sent = desk.send(prompt, PromptMentions::default())?;
    sent.map_err(|err| format!("{err:?}"))?;
    Ok(desk.read_by_agent().concat())
}

fn is_noted(told: &str, prompt: &str) -> bool {
    told.starts_with("<cresoedit-context>")
        && told.contains("Answer in German")
        && told.ends_with(&format!("</cresoedit-context>\n\n{prompt}"))
}

#[test]
fn only_messages_during_the_call_ask_for_a_spoken_answer() -> TestResult {
    let desk = desk()?;
    assert_eq!(told(&desk, "before")?, "before");
    desk.end_turn()?;

    let phone = call(&desk, &desk.chat_id()?);
    assert_eq!(told(&desk, "pending")?, "pending");
    desk.end_turn()?;
    start(&desk);
    let during = told(&desk, "during")?;
    assert!(is_noted(&during, "during"), "{during}");
    desk.end_turn()?;
    assert_eq!(told(&desk, "/compact")?, "/compact");
    desk.end_turn()?;

    phone.says.try_send(LiveClientMessage::HangUp)?;
    desk.host.run_until_parked();
    assert_eq!(told(&desk, "after")?, "after");
    // Nobody sees the note.
    let shown = desk.host.update(|cx| {
        let project = cx.global::<AgentRegistry>().workspace(&desk.project);
        let chat = project.and_then(|project| project.session(desk.chat));
        chat.map(|chat| {
            chat.messages
                .iter()
                .map(|m| m.text.clone())
                .collect::<Vec<_>>()
        })
    });
    let shown = shown.ok_or("no chat")?;
    assert_eq!(shown, ["before", "pending", "during", "/compact", "after"]);
    Ok(())
}

#[test]
fn a_message_that_waited_for_the_turn_is_noted_and_other_chats_are_not() -> TestResult {
    let desk = desk()?;
    let other = call(&desk, "another");
    start(&desk);
    assert_eq!(told(&desk, "one")?, "one");
    drop(other);
    desk.host.run_until_parked();

    let _phone = call(&desk, &desk.chat_id()?);
    start(&desk);
    assert_eq!(told(&desk, "two")?, "", "the chat works");
    let steers = desk.host.update(|cx| {
        let project = cx.global::<AgentRegistry>().workspace(&desk.project);
        let chat = project.and_then(|project| project.session(desk.chat));
        chat.and_then(|chat| chat.prompt_queue.iter().next().map(|prompt| prompt.id))
    });
    let id = steers.ok_or("nothing waits")?;
    desk.host
        .update(|cx| AgentRegistry::steer_queued_prompt(&desk.project, desk.chat, id, cx));
    desk.host.run_until_parked();
    let steered = desk.read_by_agent().concat();
    assert!(is_noted(&steered, "two"), "{steered}");
    desk.say(AgentEvent::SteerFinished {
        local_id: desk.chat,
        prompt_id: id,
        outcome: creso_agents::SteerOutcome::Injected,
    })?;

    assert_eq!(told(&desk, "three")?, "");
    desk.end_turn()?;
    let queued = desk.read_by_agent().concat();
    assert!(is_noted(&queued, "three"), "{queued}");
    Ok(())
}
