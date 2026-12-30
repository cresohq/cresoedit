//! Messages of a Live call: talking to the agent of a chat over `GET /api/v1/live`.
//!
//! Text frames carry [`LiveClientMessage`] and [`LiveServerMessage`] as JSON. Binary frames carry
//! sound as mono PCM with 16-bit little-endian samples: to the phone the turn as a little-endian
//! `u32`, then 24 kHz; from the phone what the user is saying in 16 kHz, when
//! [`LiveServerMessage::Started`] asks for it.

use async_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};

/// What the phone wants for a call.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LiveStart {
    /// The call to go on with after the connection was lost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    /// Project of the chat to talk to. Apps up to 1.1.0 send no chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    /// The chat to talk to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// Voice (`None` or unknown = the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Language the user speaks, as a tag such as `de-DE`.
    #[serde(default)]
    pub language: String,
}

impl LiveStart {
    /// The project and the chat to talk to.
    #[must_use]
    pub fn chat(&self) -> Option<(&str, &str)> {
        self.workspace_id.as_deref().zip(self.chat_id.as_deref())
    }

    /// English name of the language the user speaks, for the agent. The voice speaks no others,
    /// so a call in another language is held in English.
    #[must_use]
    pub fn language_name(&self) -> &'static str {
        let primary = self.language.split(['-', '_']).next().unwrap_or_default();
        match primary.to_ascii_lowercase().as_str() {
            "de" => "German",
            "fr" => "French",
            "es" => "Spanish",
            "it" => "Italian",
            "pt" => "Portuguese",
            "ru" => "Russian",
            "zh" => "Chinese",
            "ja" => "Japanese",
            "ko" => "Korean",
            _ => "English",
        }
    }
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
    /// The user wants to say something: stop talking. The chat works on.
    Interrupt,
    /// Stop the running turn of the chat.
    StopWork,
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
    /// The voice is starting.
    Connecting,
    /// It is the user's turn.
    Listening,
    /// The chat works, and nothing is said.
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
    /// The agent of the chat.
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
    /// The call could not start.
    Agent,
    /// The chat is closed or in the archive.
    Chat,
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

/// The agent's request that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRequest {
    /// Names the request in this call.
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
        /// The chat works, so [`LiveClientMessage::StopWork`] has something to stop.
        #[serde(default)]
        working: bool,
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
    /// The agent waits for the user.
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
    fn a_call_needs_a_project_and_a_chat() {
        let mut start = LiveStart {
            chat_id: Some(String::from("c")),
            ..LiveStart::default()
        };
        assert_eq!(start.chat(), None);
        start.workspace_id = Some(String::from("w"));
        assert_eq!(start.chat(), Some(("w", "c")));
    }

    #[test]
    fn sound_starts_with_its_turn() {
        assert_eq!(LiveFrame::sound_bytes(258, &[7, 8]), [2, 1, 0, 0, 7, 8]);
    }
}
