//! Messages of a Live call: a spoken conversation over `GET /api/v1/live`.
//!
//! Text frames carry [`LiveClientMessage`] and [`LiveServerMessage`] as JSON. Binary frames carry
//! sound as mono PCM with 16-bit little-endian samples: to the phone the turn as a little-endian
//! `u32`, then 24 kHz; from the phone what the user is saying in 16 kHz, when
//! [`LiveServerMessage::Started`] asks for it.

use async_channel::{Receiver, Sender};
use creso_agents::ProviderId;
use serde::{Deserialize, Serialize};

/// What the phone wants for a call.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LiveStart {
    /// The call to go on with after the connection was lost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    /// The saved conversation to go on with (`None` or unknown = a new one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    /// Agent to talk to (`None` = the first one that is installed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    /// Account profile of the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// Model of the agent (`None` = a fast one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Voice (`None` or unknown = the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Language the user speaks, as a tag such as `de-DE`.
    #[serde(default)]
    pub language: String,
}

/// Messages from the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveClientMessage {
    /// Starts or resumes a call. Always the first message.
    Start(LiveStart),
    /// The user said something.
    Say {
        /// The recognized text.
        text: String,
        /// [`LiveRequest::id`] of the question the user heard to its end right before. Without
        /// it, the text answers no request.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answers: Option<String>,
        /// The binary frames before it hold all of what the user said.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        recorded: bool,
    },
    /// A binary frame: more sound of what the user is saying.
    #[serde(skip)]
    Sound(Vec<u8>),
    /// The user speaks or stopped, so CresoEdit does not start to talk meanwhile. Repeated
    /// every few seconds while the user goes on.
    Hearing {
        /// Whether speech is being recognized.
        active: bool,
    },
    /// The user wants to say something: stop talking and working.
    Interrupt,
    /// The phone can neither listen nor play for now, for example during a phone call.
    Hold {
        /// Whether it starts or is over.
        active: bool,
    },
    /// Ends the call.
    HangUp,
    /// Liveness probe, answered with [`LiveServerMessage::Pong`].
    Ping,
    /// A message of a newer app.
    #[serde(other)]
    Unknown,
}

/// What the call does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveState {
    /// The agent and the voice are starting.
    Connecting,
    /// It is the user's turn.
    Listening,
    /// The agent works on an answer.
    Working,
    /// The voice speaks.
    Speaking,
}

/// Who a line of the transcript is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveSpeaker {
    /// The user.
    You,
    /// The agent of the call.
    Agent,
    /// CresoEdit itself, for example a question about a request.
    Host,
}

/// Why a call cannot start or go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveProblem {
    /// The voice model is not downloaded.
    NoVoiceModel,
    /// This installation has no program for the voice.
    NoVoice,
    /// The computer makes speech more slowly than it plays.
    TooSlow,
    /// Another device is in a call.
    Busy,
    /// No agent is installed, or it did not start.
    Agent,
    /// The voice stopped working.
    Voice,
}

/// Where a request may be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveAnswer {
    /// With a spoken yes or no, or with a tap on the phone.
    Voice,
    /// With a tap on the phone.
    Tap,
    /// On the computer only.
    Computer,
}

/// An agent's request that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRequest {
    /// Names the request in this call. Unlike [`Self::request_id`] no other chat has the same.
    pub id: String,
    /// Project of the chat.
    pub workspace_id: String,
    /// The chat that waits.
    pub chat_id: String,
    /// Correlation ID of the request.
    pub request_id: String,
    /// Name of the project.
    pub project: String,
    /// Title of the chat.
    pub chat: String,
    /// Whether it is a plan instead of a permission.
    pub plan: bool,
    /// Whether [`Self::detail`] is a command to run.
    pub command: bool,
    /// What the agent wants to do.
    pub title: String,
    /// The command or file it is about.
    pub detail: String,
    /// Where the user may answer it.
    pub answer: LiveAnswer,
    /// Option that allows it once (permissions only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_option: Option<String>,
    /// Option that rejects it (permissions only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reject_option: Option<String>,
}

/// Messages to the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveServerMessage {
    /// The call was accepted or resumed. The transcript so far follows.
    Started {
        /// Names the call in [`LiveStart::call_id`].
        call_id: String,
        /// Names the conversation in [`LiveStart::conversation_id`].
        conversation_id: String,
        /// Name of the agent.
        agent: String,
        /// The voice that speaks.
        voice: String,
        /// Voices to choose from.
        voices: Vec<String>,
        /// Whether the computer writes down the user's words itself and wants to get their sound.
        takes_sound: bool,
    },
    /// The state changed.
    State {
        /// Grows whenever the user takes the turn. Sound of an earlier turn is out of date.
        turn: u32,
        /// The new state.
        state: LiveState,
    },
    /// A new line of the transcript, or more text of one.
    Line {
        /// Number of the line.
        id: u32,
        /// Who it is from.
        who: LiveSpeaker,
        /// The whole text so far.
        text: String,
    },
    /// An agent waits for the user.
    Request(Box<LiveRequest>),
    /// The voice asks about this request now; the sound of the question follows.
    Asking {
        /// Its [`LiveRequest::id`].
        id: String,
    },
    /// A request was answered or is gone.
    RequestDone {
        /// Its [`LiveRequest::id`].
        id: String,
    },
    /// The call cannot start or go on. [`Self::Ended`] follows.
    Failed {
        /// What is wrong.
        problem: LiveProblem,
        /// Details in English.
        message: String,
    },
    /// The call is over.
    Ended,
    /// Answer to [`LiveClientMessage::Ping`].
    Pong,
}

/// One frame to the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveFrame {
    /// A text frame.
    Message(LiveServerMessage),
    /// Sound to play.
    Sound {
        /// Turn it belongs to.
        turn: u32,
        /// 24 kHz mono PCM, 16-bit little-endian.
        pcm: Vec<u8>,
    },
}

impl LiveFrame {
    /// The content of a binary frame.
    pub(crate) fn sound_bytes(turn: u32, pcm: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(pcm.len() + 4);
        bytes.extend_from_slice(&turn.to_le_bytes());
        bytes.extend_from_slice(pcm);
        bytes
    }
}

/// A phone that wants to start or resume a call, with the two ends of its connection. Dropping
/// `outgoing` closes the connection; `incoming` closes when the phone is gone.
#[derive(Debug, Clone)]
pub struct LiveCaller {
    /// The paired device.
    pub device_id: String,
    /// What it wants.
    pub start: LiveStart,
    /// Messages after the first one.
    pub incoming: Receiver<LiveClientMessage>,
    /// Frames to send.
    pub outgoing: Sender<LiveFrame>,
}

impl PartialEq for LiveCaller {
    fn eq(&self, other: &Self) -> bool {
        self.incoming.same_channel(&other.incoming)
    }
}

impl Eq for LiveCaller {}

/// A change to the projects a phone can reach, asked for in a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveProjectChange {
    /// Make a saved project available to paired devices.
    MakeAvailable {
        /// Root folder of the project.
        path: std::path::PathBuf,
    },
    /// Create a project in the folder chosen on the desktop.
    Create {
        /// Name of the new folder.
        name: String,
    },
}

/// Completion of a [`LiveProjectChange`].
#[derive(Debug, Clone)]
pub struct LiveProjectReply(Sender<Result<String, String>>);

impl LiveProjectReply {
    /// A reply and the receiver of the project's workspace ID, or of the reason it was refused.
    #[must_use]
    pub fn new() -> (Self, Receiver<Result<String, String>>) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Reports the result.
    pub fn respond(self, result: Result<String, String>) {
        let _ = self.0.try_send(result);
    }
}

impl PartialEq for LiveProjectReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for LiveProjectReply {}

#[cfg(test)]
mod tests {
    use super::{LiveClientMessage, LiveFrame, LiveStart};

    #[test]
    fn messages_of_other_versions_are_understood() -> Result<(), serde_json::Error> {
        let newer: LiveClientMessage = serde_json::from_str(r#"{"type":"wave","hands":2}"#)?;
        assert_eq!(newer, LiveClientMessage::Unknown);
        let short: LiveClientMessage = serde_json::from_str(r#"{"type":"start"}"#)?;
        assert_eq!(short, LiveClientMessage::Start(LiveStart::default()));
        Ok(())
    }

    #[test]
    fn sound_starts_with_its_turn() {
        assert_eq!(LiveFrame::sound_bytes(258, &[7, 8]), [2, 1, 0, 0, 7, 8]);
    }
}
