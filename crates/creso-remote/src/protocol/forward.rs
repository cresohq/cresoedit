//! Sends a [`RemoteCommand`] to another process and its answer back.

use std::pin::Pin;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tracing::warn;

use super::RemoteCommand;
use crate::reply::Reply;

/// Gives an answer that came as JSON to whoever waits for it. `None`: there will be no answer.
pub type AnswerJson = Box<dyn FnOnce(Option<Value>) + Send>;

/// The answer as JSON, or `None` when the command is dropped without one.
pub type JsonAnswer = Pin<Box<dyn Future<Output = Option<Value>> + Send>>;

trait Visit {
    type Out;
    fn visit<T: Serialize + DeserializeOwned + Send + 'static>(
        self,
        reply: &mut Reply<T>,
    ) -> Self::Out;
}

struct Here;

impl Visit for Here {
    type Out = AnswerJson;

    fn visit<T: DeserializeOwned + Send + 'static>(self, reply: &mut Reply<T>) -> AnswerJson {
        let reply = reply.clone();
        Box::new(move |answer| match answer.map(serde_json::from_value) {
            Some(Ok(answer)) => reply.respond(answer),
            Some(Err(err)) => warn!(%err, "An answer for the Remote Companion is not understood"),
            // Dropping the reply tells the phone.
            None => {}
        })
    }
}

struct There;

impl Visit for There {
    type Out = JsonAnswer;

    fn visit<T: Serialize + Send + 'static>(self, reply: &mut Reply<T>) -> JsonAnswer {
        let (sender, receiver) = Reply::new();
        *reply = sender;
        Box::pin(async move {
            let answer = receiver.recv().await.ok()?;
            serde_json::to_value(answer)
                .inspect_err(|err| warn!(%err, "An answer for the Remote Companion was not sent"))
                .ok()
        })
    }
}

impl RemoteCommand {
    /// Where the answer goes that another process gives to this command, if somebody waits.
    pub fn answer_here(&mut self) -> Option<AnswerJson> {
        self.visit_reply(Here)
    }

    /// The answer to this command, which came from another process.
    pub fn answer_there(&mut self) -> Option<JsonAnswer> {
        self.visit_reply(There)
    }

    fn visit_reply<V: Visit>(&mut self, visit: V) -> Option<V::Out> {
        Some(match self {
            Self::SendPrompt { reply, .. } => visit.visit(reply.as_mut()?),
            Self::RespondPermission { reply, .. }
            | Self::RespondPlan { reply, .. }
            | Self::RespondSetup { reply, .. }
            | Self::RestoreArchivedChat { reply, .. } => visit.visit(reply.as_mut()?),
            Self::EditQueuedPrompt { reply, .. } | Self::RemoveQueuedPrompt { reply, .. } => {
                visit.visit(reply)
            }
            Self::SchedulePrompt { reply, .. } => visit.visit(reply),
            Self::SwitchChatAccount { reply, .. } | Self::SwitchChatProvider { reply, .. } => {
                visit.visit(reply)
            }
            Self::ListProviderModels { reply, .. } => visit.visit(reply),
            Self::ReadAccountUsage { reply, .. } => visit.visit(reply),
            Self::ListPromptCommands { reply, .. } => visit.visit(reply),
            // The program that serves the phones answers the first five itself; nobody waits for
            // the others.
            Self::Routine { .. }
            | Self::FindFiles { .. }
            | Self::OpenLiveCall(_)
            | Self::ReadAloud(_)
            | Self::Dictate { .. }
            | Self::SendQueuedPromptNow { .. }
            | Self::SteerQueuedPrompt { .. }
            | Self::SendScheduledPromptNow { .. }
            | Self::RemoveScheduledPrompt { .. }
            | Self::StopBackgroundTask { .. }
            | Self::CancelWakeup { .. }
            | Self::CancelUsageLimitContinue { .. }
            | Self::CancelTurn { .. }
            | Self::SetConfigOption { .. }
            | Self::CreateChat { .. }
            | Self::ArchiveChat { .. }
            | Self::SetChatMarked { .. }
            | Self::RenameChat { .. }
            | Self::RefreshGit { .. }
            | Self::OpenComputer(_)
            | Self::Connect(_)
            | Self::PilotControl { .. } => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::RemoteCommand;
    use crate::reply::Reply;

    #[test]
    fn an_answer_finds_its_way_back() -> Result<(), Box<dyn std::error::Error>> {
        for wanted in [Ok(()), Err(String::from("The chat is closed."))] {
            let (reply, answer) = Reply::new();
            let mut command = RemoteCommand::RestoreArchivedChat {
                workspace_id: "w".into(),
                chat_id: "c".into(),
                reply: Some(reply),
            };
            let here = command.answer_here().ok_or("nobody waits")?;
            let mut there: RemoteCommand = serde_json::from_str(&serde_json::to_string(&command)?)?;
            drop(command);
            let json = there.answer_there().ok_or("nobody answers")?;
            let RemoteCommand::RestoreArchivedChat {
                reply: Some(reply), ..
            } = there
            else {
                return Err("another command arrived".into());
            };
            reply.respond(wanted.clone());
            here(futures_util::FutureExt::now_or_never(json).flatten());
            assert_eq!(answer.try_recv()?, wanted);
        }
        Ok(())
    }

    #[test]
    fn a_dropped_command_is_not_answered() {
        let (reply, answer) = Reply::new();
        let mut command = RemoteCommand::RestoreArchivedChat {
            workspace_id: "w".into(),
            chat_id: "c".into(),
            reply: Some(reply),
        };
        let here = command.answer_here();
        drop(command);
        if let Some(here) = here {
            here(None);
        }
        assert!(answer.is_closed());
    }
}
