//! Commands of a phone that only an editor can carry out, on their way through another process.
//!
//! The chat manager serves the phones. Live calls, reading aloud, the Whisper model of dictation,
//! Creso Pilot, routines, and the list of files are in the editor: the manager sends it an
//! [`EditorCall`] and passes on what both sides say.

use async_channel::{Receiver, Sender};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::live_call::{
    LiveCaller, LiveClientMessage, LiveFrame, LiveProblem, LiveServerMessage, LiveStart,
};
use crate::pilot::PilotControl;
use crate::protocol::{
    Dictation, DictationError, DictationReply, FileMatchDto, FindFilesError, FindFilesReply,
    RemoteCommand,
};
use crate::read_aloud::{ReadAloudAt, ReadAloudCaller, ReadAloudEnded, ReadAloudFrame};
use crate::reply::Reply;
use crate::routines::{RoutineAction, RoutineAnswer, RoutineError, RoutineReply};

/// What an editor does for a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorCall {
    /// [`RemoteCommand::OpenLiveCall`]
    Live {
        /// The paired device.
        device_id: String,
        /// What it wants.
        start: LiveStart,
    },
    /// [`RemoteCommand::ReadAloud`]
    ReadAloud {
        /// Markdown text of the reply.
        text: String,
        /// First sentence to read (0-based).
        #[serde(default)]
        from: usize,
    },
    /// [`RemoteCommand::PilotControl`]
    Pilot {
        /// The workspace ID.
        workspace_id: String,
        /// The button.
        action: PilotControl,
    },
    /// [`RemoteCommand::Routine`]
    Routine {
        /// The workspace ID.
        workspace_id: String,
        /// What to do.
        action: RoutineAction,
    },
    /// [`RemoteCommand::FindFiles`]
    FindFiles {
        /// The workspace ID.
        workspace_id: String,
        /// What the user typed.
        query: String,
    },
    /// [`RemoteCommand::Dictate`]
    Dictate(Dictation),
    /// [`RemoteCommand::RefreshGit`]
    RefreshGit {
        /// The workspace ID.
        workspace_id: String,
    },
}

/// Bytes as text, because the connection carries JSON.
#[derive(Clone, PartialEq, Eq)]
pub struct Pcm(pub Vec<u8>);

/// What somebody said does not belong into a log.
impl std::fmt::Debug for Pcm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Pcm({} bytes)", self.0.len())
    }
}

impl Serialize for Pcm {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&BASE64_STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Pcm {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = BASE64_STANDARD.decode(text);
        bytes.map(Self).map_err(serde::de::Error::custom)
    }
}

/// What the editor says to the phone of a call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorSays {
    /// A message of a Live call.
    Live(LiveServerMessage),
    /// Sound of a Live call.
    LiveSound {
        /// Turn it belongs to.
        turn: u32,
        /// The sound.
        pcm: Pcm,
    },
    /// Where the next sound of a read-aloud reply starts.
    ReadAt(ReadAloudAt),
    /// Sound of a reply that is read.
    Sound(Pcm),
    /// How reading ended.
    Read(ReadAloudEnded),
    /// What became of a routine action.
    Routine(Result<RoutineAnswer, RoutineError>),
    /// The files that match.
    Files(Result<Vec<FileMatchDto>, FindFilesError>),
    /// What the user dictated.
    Text(Result<String, DictationError>),
    /// Nothing follows.
    End,
}

/// What the phone of a call says to the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneSays {
    /// A message of a Live call.
    Live(LiveClientMessage),
    /// What the user is saying.
    Sound(Pcm),
    /// The phone is gone.
    End,
}

/// The way to a phone that waits. Dropping it ends its connection.
#[derive(Debug, Clone)]
pub struct Reach(Way);

#[derive(Debug, Clone)]
enum Way {
    Live(Sender<LiveFrame>, Receiver<LiveClientMessage>),
    ReadAloud(Sender<ReadAloudFrame>),
    Routine(RoutineReply),
    Files(FindFilesReply),
    Text(DictationReply),
    /// Nobody waits.
    Nobody,
}

impl RemoteCommand {
    /// The command as a call for an editor, and the way back to the phone. Every other command
    /// comes back.
    ///
    /// # Errors
    /// Returns a command the chat logic carries out itself.
    pub fn for_editor(self) -> Result<(EditorCall, Reach), Box<Self>> {
        let (call, way) = match self {
            Self::OpenLiveCall(caller) => (
                EditorCall::Live {
                    device_id: caller.device_id,
                    start: caller.start,
                },
                Way::Live(caller.outgoing, caller.incoming),
            ),
            Self::ReadAloud(caller) => (
                EditorCall::ReadAloud {
                    text: caller.text,
                    from: caller.from,
                },
                Way::ReadAloud(caller.outgoing),
            ),
            Self::Routine {
                workspace_id,
                action,
                reply,
            } => (
                EditorCall::Routine {
                    workspace_id,
                    action,
                },
                Way::Routine(reply),
            ),
            Self::FindFiles {
                workspace_id,
                query,
                reply,
            } => (
                EditorCall::FindFiles {
                    workspace_id,
                    query,
                },
                Way::Files(reply),
            ),
            Self::Dictate { what, reply } => (EditorCall::Dictate(what), Way::Text(reply)),
            Self::PilotControl {
                workspace_id,
                action,
            } => (
                EditorCall::Pilot {
                    workspace_id,
                    action,
                },
                Way::Nobody,
            ),
            other => return Err(Box::new(other)),
        };
        Ok((call, Reach(way)))
    }
}

impl Reach {
    /// Whether something comes back, so the way has to be kept.
    #[must_use]
    pub const fn waits(&self) -> bool {
        !matches!(self.0, Way::Nobody)
    }

    /// Passes on what the editor says. Returns whether more may follow.
    pub fn take(&self, says: EditorSays) -> bool {
        match (&self.0, says) {
            (Way::Live(phone, _), EditorSays::Live(message)) => {
                phone.try_send(LiveFrame::Message(message)).is_ok()
            }
            (Way::Live(phone, _), EditorSays::LiveSound { turn, pcm }) => {
                let frame = LiveFrame::Sound { turn, pcm: pcm.0 };
                phone.try_send(frame).is_ok()
            }
            (Way::ReadAloud(phone), EditorSays::ReadAt(at)) => {
                phone.try_send(ReadAloudFrame::At(at)).is_ok()
            }
            (Way::ReadAloud(phone), EditorSays::Sound(pcm)) => {
                phone.try_send(ReadAloudFrame::Sound(pcm.0)).is_ok()
            }
            (Way::ReadAloud(phone), EditorSays::Read(end)) => {
                let _ = phone.try_send(ReadAloudFrame::Ended(end));
                false
            }
            (Way::Routine(reply), EditorSays::Routine(result)) => {
                reply.clone().respond(result);
                false
            }
            (Way::Files(reply), EditorSays::Files(files)) => {
                reply.clone().respond(files);
                false
            }
            (Way::Text(reply), EditorSays::Text(text)) => {
                reply.clone().respond(text);
                false
            }
            _ => false,
        }
    }

    /// The next thing the phone says; the last one is [`PhoneSays::End`]. Waits for ever when it
    /// only wants an answer.
    pub async fn next(&self) -> PhoneSays {
        match &self.0 {
            Way::Live(_, phone) => match phone.recv().await {
                Ok(LiveClientMessage::Sound(pcm)) => PhoneSays::Sound(Pcm(pcm)),
                Ok(message) => PhoneSays::Live(message),
                Err(_) => PhoneSays::End,
            },
            Way::ReadAloud(phone) => {
                phone.closed().await;
                PhoneSays::End
            }
            Way::Routine(_) | Way::Files(_) | Way::Text(_) | Way::Nobody => {
                std::future::pending().await
            }
        }
    }

    /// Tells the phone that no editor is open.
    pub fn refuse(self) {
        let closed = "CresoEdit is closed on the computer. Open it there first.";
        match self.0 {
            Way::Live(phone, _) => {
                let failed = LiveServerMessage::Failed {
                    problem: LiveProblem::Agent,
                    message: closed.to_owned(),
                };
                for message in [failed, LiveServerMessage::Ended] {
                    // A phone that is gone needs no answer.
                    let _ = phone.try_send(LiveFrame::Message(message));
                }
            }
            Way::ReadAloud(phone) => {
                let _ = phone.try_send(ReadAloudFrame::Ended(ReadAloudEnded::failed(closed)));
            }
            Way::Routine(reply) => reply.respond(Err(RoutineError::Off)),
            Way::Files(reply) => reply.respond(Err(FindFilesError::NotOpen)),
            Way::Text(reply) => reply.respond(Err(DictationError::NotOpen)),
            Way::Nobody => {}
        }
    }
}

/// The editor's end of a call. Dropping it ends what the call started.
#[derive(Debug)]
pub struct PhoneLine {
    phone: Option<Sender<LiveClientMessage>>,
    editor: Says,
}

/// What the editor says, before it is a message.
#[derive(Debug, Clone)]
pub enum Says {
    /// Frames of a Live call.
    Live(Receiver<LiveFrame>),
    /// Frames of a reply that is read.
    ReadAloud(Receiver<ReadAloudFrame>),
    /// The answer to a routine action.
    Routine(Receiver<Result<RoutineAnswer, RoutineError>>),
    /// The files that match.
    Files(Receiver<Result<Vec<FileMatchDto>, FindFilesError>>),
    /// What the user dictated.
    Text(Receiver<Result<String, DictationError>>),
    /// Nothing.
    Nothing,
}

impl EditorCall {
    /// The command for this editor, and its end of the connection to the phone.
    #[must_use]
    pub fn open(self) -> (RemoteCommand, PhoneLine) {
        let mut phone = None;
        let (command, editor) = match self {
            Self::Live { device_id, start } => {
                let (says, incoming) = async_channel::unbounded();
                let (outgoing, frames) = async_channel::unbounded();
                phone = Some(says);
                let caller = LiveCaller {
                    device_id,
                    start,
                    incoming,
                    outgoing,
                };
                (RemoteCommand::OpenLiveCall(caller), Says::Live(frames))
            }
            Self::ReadAloud { text, from } => {
                let (outgoing, frames) = async_channel::unbounded();
                let caller = ReadAloudCaller {
                    text,
                    from,
                    outgoing,
                };
                (RemoteCommand::ReadAloud(caller), Says::ReadAloud(frames))
            }
            Self::Routine {
                workspace_id,
                action,
            } => {
                let (reply, answer) = Reply::new();
                let command = RemoteCommand::Routine {
                    workspace_id,
                    action,
                    reply,
                };
                (command, Says::Routine(answer))
            }
            Self::FindFiles {
                workspace_id,
                query,
            } => {
                let (reply, answer) = Reply::new();
                let command = RemoteCommand::FindFiles {
                    workspace_id,
                    query,
                    reply,
                };
                (command, Says::Files(answer))
            }
            Self::Dictate(what) => {
                let (reply, answer) = Reply::new();
                (RemoteCommand::Dictate { what, reply }, Says::Text(answer))
            }
            Self::Pilot {
                workspace_id,
                action,
            } => {
                let command = RemoteCommand::PilotControl {
                    workspace_id,
                    action,
                };
                (command, Says::Nothing)
            }
            Self::RefreshGit { workspace_id } => {
                (RemoteCommand::RefreshGit { workspace_id }, Says::Nothing)
            }
        };
        (command, PhoneLine { phone, editor })
    }
}

impl PhoneLine {
    /// Passes on what the phone says. Returns `false` when it is gone and the line can be dropped.
    #[must_use]
    pub fn take(&self, says: PhoneSays) -> bool {
        let message = match says {
            PhoneSays::Live(message) => message,
            PhoneSays::Sound(pcm) => LiveClientMessage::Sound(pcm.0),
            PhoneSays::End => return false,
        };
        // A call that ended says so itself.
        self.phone
            .as_ref()
            .is_none_or(|phone| phone.try_send(message).is_ok() || !phone.is_closed())
    }

    /// What the editor says.
    #[must_use]
    pub fn says(&self) -> Says {
        self.editor.clone()
    }
}

impl Says {
    /// The next thing the editor says; the last one is [`EditorSays::End`].
    pub async fn next(&self) -> EditorSays {
        let said = match self {
            Self::Live(frames) => frames.recv().await.map(|frame| match frame {
                LiveFrame::Message(message) => EditorSays::Live(message),
                LiveFrame::Sound { turn, pcm } => EditorSays::LiveSound {
                    turn,
                    pcm: Pcm(pcm),
                },
            }),
            Self::ReadAloud(frames) => frames.recv().await.map(|frame| match frame {
                ReadAloudFrame::At(at) => EditorSays::ReadAt(at),
                ReadAloudFrame::Sound(pcm) => EditorSays::Sound(Pcm(pcm)),
                ReadAloudFrame::Ended(end) => EditorSays::Read(end),
            }),
            Self::Routine(answer) => answer.recv().await.map(EditorSays::Routine),
            Self::Files(answer) => answer.recv().await.map(EditorSays::Files),
            Self::Text(answer) => answer.recv().await.map(EditorSays::Text),
            Self::Nothing => return EditorSays::End,
        };
        said.unwrap_or(EditorSays::End)
    }
}

#[cfg(test)]
mod tests;
