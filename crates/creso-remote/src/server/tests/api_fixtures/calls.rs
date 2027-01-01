//! Messages of a Live call as both sides write them.

use serde_json::{Value, json};

use super::{TestResult, check, fixture, list};
use crate::live_call::{
    LiveAnswer, LiveClientMessage, LiveFrame, LiveProblem, LiveRequest, LiveServerMessage,
    LiveSpeaker, LiveState,
};
use crate::read_aloud::{ReadAloudAt, ReadAloudEnded, ReadAloudReason};

fn request(id: &str, answer: LiveAnswer) -> LiveRequest {
    LiveRequest {
        id: format!("ws-1/chat-1/{id}"),
        workspace_id: String::from("ws-1"),
        chat_id: String::from("chat-1"),
        request_id: String::from(id),
        project: String::from("shop"),
        chat: String::from("Fix the cart"),
        plan: false,
        command: true,
        title: String::from("Run command"),
        detail: String::from("cargo test"),
        answer,
        allow_option: Some(String::from("allow")),
        reject_option: Some(String::from("reject")),
    }
}

fn messages() -> Vec<LiveServerMessage> {
    let plan = LiveRequest {
        plan: true,
        command: false,
        title: String::from("New checkout"),
        detail: String::from("Splits the checkout into three steps."),
        allow_option: None,
        reject_option: None,
        ..request("2", LiveAnswer::Tap)
    };
    let mut messages = vec![LiveServerMessage::Started {
        call_id: String::from("call-1"),
        agent: String::from("Codex"),
        takes_sound: true,
    }];
    let states = [
        LiveState::Connecting,
        LiveState::Listening,
        LiveState::Working,
        LiveState::Speaking,
    ];
    messages.extend(
        (0..)
            .zip(states)
            .map(|(turn, state)| LiveServerMessage::State {
                turn,
                state,
                working: state == LiveState::Working,
            }),
    );
    let speakers = [LiveSpeaker::You, LiveSpeaker::Agent, LiveSpeaker::Host];
    messages.extend(
        (0..)
            .zip(speakers)
            .map(|(id, who)| LiveServerMessage::Line {
                id,
                who,
                text: format!("Line {id}"),
            }),
    );
    messages.push(LiveServerMessage::Request(Box::new(request(
        "1",
        LiveAnswer::Voice,
    ))));
    messages.push(LiveServerMessage::Request(Box::new(plan)));
    messages.push(LiveServerMessage::Request(Box::new(request(
        "3",
        LiveAnswer::Computer,
    ))));
    messages.push(LiveServerMessage::Asking {
        id: String::from("ws-1/chat-1/1"),
    });
    messages.push(LiveServerMessage::RequestDone {
        id: String::from("ws-1/chat-1/1"),
    });
    messages.extend(
        [
            LiveProblem::NoVoiceModel,
            LiveProblem::NoVoice,
            LiveProblem::TooSlow,
            LiveProblem::Busy,
            LiveProblem::Agent,
            LiveProblem::Chat,
            LiveProblem::Voice,
        ]
        .map(|problem| LiveServerMessage::Failed {
            problem,
            message: String::from("What is wrong."),
        }),
    );
    messages.extend([LiveServerMessage::Ended, LiveServerMessage::Pong]);
    messages
}

/// `calls.json`: `sent` lists what the app sends in a call, written by hand; recording fills in
/// how the server reads it, and what it sends itself.
#[test]
fn api_fixtures_of_calls_are_current() -> TestResult {
    let mut calls = fixture("calls.json")?;
    for message in list(&mut calls, "sent")? {
        let read: LiveClientMessage =
            serde_json::from_value(message.get("send").ok_or("nothing to send")?.clone())?;
        assert_ne!(read, LiveClientMessage::Unknown);
        let fields = message.as_object_mut().ok_or("not a message")?;
        fields.insert(String::from("message"), json!(format!("{read:?}")));
    }
    let received = messages()
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<Value>, _>>()?;
    let calls = calls.as_object_mut().ok_or("not an object")?;
    calls.insert(String::from("received"), json!(received));
    let sound = LiveFrame::sound_bytes(258, &[1, 0, 255, 127]);
    calls.insert(String::from("sound"), json!(sound));
    let ended = [
        ReadAloudEnded {
            reason: ReadAloudReason::Done,
            message: None,
        },
        ReadAloudEnded {
            reason: ReadAloudReason::Stopped,
            message: None,
        },
        ReadAloudEnded::failed("What is wrong."),
    ];
    calls.insert(String::from("read_aloud_ended"), json!(ended));
    let at = ReadAloudAt {
        at: 2,
        weights: vec![40, 25],
        tempo: Some(100),
    };
    calls.insert(String::from("read_aloud_at"), json!(at));
    check("calls.json", &json!(calls))
}
