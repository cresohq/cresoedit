use std::error::Error;

use futures_util::FutureExt as _;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::*;
use crate::live_call::LiveState;
use crate::read_aloud::{ReadAloudAt, ReadAloudReason};

type Outcome = Result<(), Box<dyn Error>>;

/// What arrives in the other process.
fn sent<T: Serialize + DeserializeOwned>(message: &T) -> Result<T, serde_json::Error> {
    serde_json::from_str(&serde_json::to_string(message)?)
}

/// Sends `command` to an editor.
fn relayed(command: RemoteCommand) -> Result<(RemoteCommand, PhoneLine, Reach), Box<dyn Error>> {
    let (call, reach) = command.for_editor().map_err(|_| "not for an editor")?;
    let (command, line) = sent(&call)?.open();
    Ok((command, line, reach))
}

/// What the editor said so far.
fn heard(line: &PhoneLine) -> Result<EditorSays, Box<dyn Error>> {
    let says = line.says().next().now_or_never().ok_or("nothing said")?;
    Ok(sent(&says)?)
}

#[test]
fn a_live_call_goes_both_ways_until_one_side_leaves() -> Outcome {
    let (phone_says, incoming) = async_channel::unbounded();
    let (outgoing, phone_hears) = async_channel::unbounded();
    let (command, line, reach) = relayed(RemoteCommand::OpenLiveCall(LiveCaller {
        device_id: "phone".into(),
        start: LiveStart {
            language: "de-DE".into(),
            ..LiveStart::default()
        },
        incoming,
        outgoing,
    }))?;
    let RemoteCommand::OpenLiveCall(caller) = command else {
        return Err("another command".into());
    };
    assert_eq!(
        (&*caller.device_id, &*caller.start.language),
        ("phone", "de-DE")
    );

    for message in [
        LiveClientMessage::Hearing { active: true },
        LiveClientMessage::Sound(vec![0, 255, 7]),
    ] {
        phone_says.try_send(message.clone())?;
        let says = reach
            .next()
            .now_or_never()
            .ok_or("the phone is not heard")?;
        assert!(line.take(sent(&says)?));
        assert_eq!(caller.incoming.try_recv()?, message);
    }
    let state = LiveServerMessage::State {
        turn: 2,
        state: LiveState::Listening,
        working: false,
    };
    for frame in [
        LiveFrame::Message(state),
        LiveFrame::Sound {
            turn: 2,
            pcm: vec![1, 2, 3],
        },
    ] {
        caller.outgoing.try_send(frame.clone())?;
        assert!(reach.take(heard(&line)?));
        assert_eq!(phone_hears.try_recv()?, frame);
    }

    drop(phone_says);
    let end = reach.next().now_or_never().ok_or("the phone still talks")?;
    assert!(!line.take(sent(&end)?));
    drop(line);
    assert!(caller.outgoing.is_closed(), "the call hears of it");
    drop(caller);
    Ok(())
}

#[test]
fn a_reply_that_is_read_stops_when_the_phone_leaves() -> Outcome {
    let (outgoing, phone_hears) = async_channel::unbounded();
    let (command, line, reach) = relayed(RemoteCommand::ReadAloud(ReadAloudCaller {
        text: "Done.".into(),
        from: 2,
        outgoing,
    }))?;
    let RemoteCommand::ReadAloud(caller) = command else {
        return Err("another command".into());
    };
    assert_eq!(caller.text, "Done.");
    assert_eq!(caller.from, 2);
    let at = ReadAloudFrame::At(ReadAloudAt {
        at: 2,
        weights: vec![10, 20],
        tempo: Some(100),
    });
    caller.outgoing.try_send(at.clone())?;
    assert!(reach.take(heard(&line)?));
    assert_eq!(phone_hears.try_recv()?, at);
    let sound = ReadAloudFrame::Sound(vec![9; 5]);
    caller.outgoing.try_send(sound.clone())?;
    assert!(reach.take(heard(&line)?));
    assert_eq!(phone_hears.try_recv()?, sound);
    assert!(reach.next().now_or_never().is_none(), "it still listens");
    drop(phone_hears);
    assert_eq!(reach.next().now_or_never(), Some(PhoneSays::End));

    let end = ReadAloudEnded {
        reason: ReadAloudReason::Done,
        message: None,
    };
    caller.outgoing.try_send(ReadAloudFrame::Ended(end))?;
    assert!(!reach.take(heard(&line)?), "nothing follows");
    Ok(())
}

#[test]
fn answers_come_back_once() -> Outcome {
    let (reply, answer) = Reply::new();
    let (command, line, reach) = relayed(RemoteCommand::Routine {
        workspace_id: "w".into(),
        action: RoutineAction::Pause { id: "r".into() },
        reply,
    })?;
    let RemoteCommand::Routine { reply, action, .. } = command else {
        return Err("another command".into());
    };
    assert_eq!(action, RoutineAction::Pause { id: "r".into() });
    let wanted = Err(RoutineError::Invalid("No name.".into()));
    reply.respond(wanted.clone());
    assert!(!reach.take(heard(&line)?));
    assert_eq!(answer.try_recv()?, wanted);
    Ok(())
}

#[test]
fn files_come_back_once() -> Outcome {
    let (reply, answer) = Reply::new();
    let (command, line, reach) = relayed(RemoteCommand::FindFiles {
        workspace_id: "w".into(),
        query: "main".into(),
        reply,
    })?;
    let RemoteCommand::FindFiles { reply, query, .. } = command else {
        return Err("another command".into());
    };
    assert_eq!(query, "main");
    let wanted = Ok(vec![FileMatchDto {
        path: "src/main.rs".into(),
        folder: false,
    }]);
    reply.respond(wanted.clone());
    assert!(!reach.take(heard(&line)?));
    assert_eq!(answer.try_recv()?, wanted);
    Ok(())
}

#[test]
fn a_recording_goes_there_and_its_text_comes_back() -> Outcome {
    let (reply, answer) = Reply::new();
    let sound = Dictation::WriteDown(Pcm(vec![1, 2, 255]));
    let what = sound.clone();
    let (command, line, reach) = relayed(RemoteCommand::Dictate { what, reply })?;
    let RemoteCommand::Dictate { what, reply } = command else {
        return Err("another command".into());
    };
    assert_eq!(what, sound);
    reply.respond(Ok(String::from("Hello")));
    assert!(!reach.take(heard(&line)?));
    assert_eq!(answer.try_recv()?, Ok(String::from("Hello")));
    Ok(())
}

#[test]
fn without_an_editor_every_phone_gets_an_answer() -> Outcome {
    let (outgoing, live) = async_channel::unbounded();
    let (_says, incoming) = async_channel::unbounded();
    let (loud, read) = async_channel::unbounded();
    let (routine, routine_answer) = Reply::new();
    let (files, files_answer) = Reply::new();
    let (dictated, dictation_answer) = Reply::new();
    for command in [
        RemoteCommand::OpenLiveCall(LiveCaller {
            device_id: String::new(),
            start: LiveStart::default(),
            incoming,
            outgoing,
        }),
        RemoteCommand::ReadAloud(ReadAloudCaller {
            text: String::new(),
            from: 0,
            outgoing: loud,
        }),
        RemoteCommand::Routine {
            workspace_id: "w".into(),
            action: RoutineAction::NewForm,
            reply: routine,
        },
        RemoteCommand::FindFiles {
            workspace_id: "w".into(),
            query: String::new(),
            reply: files,
        },
        RemoteCommand::Dictate {
            what: Dictation::Prepare,
            reply: dictated,
        },
    ] {
        let (_, reach) = command.for_editor().map_err(|_| "not for an editor")?;
        reach.refuse();
    }
    assert!(matches!(
        live.try_recv()?,
        LiveFrame::Message(LiveServerMessage::Failed { .. })
    ));
    assert_eq!(
        live.try_recv()?,
        LiveFrame::Message(LiveServerMessage::Ended)
    );
    assert!(matches!(
        read.try_recv()?,
        ReadAloudFrame::Ended(end) if end.reason == ReadAloudReason::Failed
    ));
    assert_eq!(routine_answer.try_recv()?, Err(RoutineError::Off));
    assert_eq!(files_answer.try_recv()?, Err(FindFilesError::NotOpen));
    assert_eq!(dictation_answer.try_recv()?, Err(DictationError::NotOpen));
    Ok(())
}

#[test]
fn the_chat_logic_keeps_its_own_commands() {
    let command = RemoteCommand::CancelTurn {
        workspace_id: "w".into(),
        chat_id: "c".into(),
    };
    assert!(command.for_editor().is_err());
}
