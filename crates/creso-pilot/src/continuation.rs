//! Which chat an agent start of the current run uses.
//!
//! A provider entry whose chat ended with a usage limit continues that chat when it runs again
//! in the same run ([`ChatStart::Continue`]), so one issue on one provider stays in one chat.
//! Every other start opens a new chat whose prompt says why ([`NewChat`]).

use creso_agents::ProviderId;

use crate::{FailureKind, retry_prompt, takeover_prompt};

/// Whether a chat that ended with `kind` is kept to be continued when its provider entry runs
/// again in the same run.
pub const fn keeps_chat(kind: FailureKind) -> bool {
    matches!(kind, FailureKind::UsageLimit)
}

/// What the run knows when it starts a provider entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StartFacts<'a> {
    /// Chat of the started provider entry that a usage limit interrupted in this run and that
    /// was not found impossible to continue.
    pub limited_chat: Option<&'a str>,
    /// Why the previous provider of this round stopped (another provider takes over).
    pub last_failure: Option<(ProviderId, FailureKind)>,
    /// Why the newest earlier chat of this run ended before it was finished (kept across
    /// waits for a provider).
    pub interrupted: Option<(ProviderId, FailureKind)>,
    /// Why the failed run this run retries ended (manual Retry).
    pub retry_reason: Option<&'a str>,
}

/// How the agent starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatStart<'a> {
    /// Send [`crate::limit_resume_prompt`] into this existing chat.
    Continue(&'a str),
    /// Open a new chat.
    New(NewChat<'a>),
}

/// Prompt of a new chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewChat<'a> {
    /// The plain workflow (first start of the issue).
    Workflow,
    /// Another provider stopped this round: this one takes over.
    Takeover {
        /// Provider that stopped.
        previous: ProviderId,
        /// Why it stopped.
        kind: FailureKind,
    },
    /// An earlier chat of this run ended before it was finished and cannot be continued: the
    /// worktree may contain its work.
    Interrupted {
        /// Provider of that chat.
        previous: ProviderId,
        /// Why it ended.
        kind: FailureKind,
        /// Why the failed run this run retries ended, if it is a retry.
        retry_reason: Option<&'a str>,
    },
    /// A failed run is retried and its chat cannot be continued.
    Retry {
        /// Why the failed run ended.
        reason: &'a str,
    },
}

impl NewChat<'_> {
    /// The new chat's first prompt around the expanded `workflow`.
    pub fn prompt(self, workflow: &str) -> String {
        match self {
            Self::Workflow => workflow.to_owned(),
            Self::Takeover { previous, kind } => {
                takeover_prompt(workflow, previous.display_name(), kind.label())
            }
            Self::Interrupted {
                previous,
                kind,
                retry_reason,
            } => {
                let stopped = format!("{} stopped ({}).", previous.display_name(), kind.label());
                let reason = match retry_reason {
                    Some(reason) => format!("{reason} After the retry, {stopped}"),
                    None => stopped,
                };
                retry_prompt(workflow, &reason)
            }
            Self::Retry { reason } => retry_prompt(workflow, reason),
        }
    }
}

/// Decides how the agent of a provider entry starts.
pub const fn plan_chat_start<'a>(facts: &StartFacts<'a>) -> ChatStart<'a> {
    if let Some(chat) = facts.limited_chat {
        return ChatStart::Continue(chat);
    }
    let new = match (facts.last_failure, facts.interrupted, facts.retry_reason) {
        (Some((previous, kind)), _, _) => NewChat::Takeover { previous, kind },
        (None, Some((previous, kind)), retry_reason) => NewChat::Interrupted {
            previous,
            kind,
            retry_reason,
        },
        (None, None, Some(reason)) => NewChat::Retry { reason },
        (None, None, None) => NewChat::Workflow,
    };
    ChatStart::New(new)
}

#[cfg(test)]
mod tests;
