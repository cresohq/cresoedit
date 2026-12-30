//! Which chat an agent start of the current run uses.
//!
//! Each issue run stays in one chat ([`ChatStart::Continue`]): when another provider, account,
//! model, or thinking level takes over, or when a failed/stopped run is retried, Pilot switches
//! that existing chat in place and sends the matching continuation prompt ([`ContinueChat`]).
//! Only when no chat exists yet — or the existing chat cannot be continued — does Pilot open a
//! new chat ([`ChatStart::New`], [`NewChat`]).

use creso_agents::ProviderId;

use crate::{
    FailureKind, PromptContext, RETAINED_REASON, conflict_prompt, continue_takeover_prompt,
    limit_resume_prompt, resume_prompt, retry_prompt, takeover_prompt,
};

/// What the run knows when it starts a provider entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StartFacts<'a> {
    /// Existing chat of this run (from an earlier turn in this run or from a retried/stopped
    /// run), when it has not been found impossible to continue.
    pub existing_chat: Option<&'a str>,
    /// `true` when `existing_chat` has no messages yet (for example, the previous provider failed
    /// before its opening workflow prompt was dispatched).
    pub chat_is_empty: bool,
    /// Whether the started provider entry is the exact same entry that ran the last turn in
    /// `existing_chat` (with no other provider entry running in between).
    pub same_entry: bool,
    /// Why the previous provider of this round stopped (another provider takes over).
    pub last_failure: Option<(ProviderId, FailureKind)>,
    /// Why the newest earlier turn of this run ended before it was finished (kept across
    /// waits for a provider).
    pub interrupted: Option<(ProviderId, FailureKind)>,
    /// Why the failed or stopped run this run retries ended.
    pub retry_reason: Option<&'a str>,
    /// The run is resolving a merge conflict.
    pub conflict: bool,
}

/// How the agent starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatStart<'a> {
    /// Continue this existing chat (switching provider, account, model, or config in place when
    /// needed).
    Continue {
        /// Chat id to continue.
        chat_id: &'a str,
        /// Prompt to send into it.
        prompt: ContinueChat<'a>,
    },
    /// Open a new chat.
    New(NewChat<'a>),
}

/// Prompt sent into an existing chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContinueChat<'a> {
    /// The run resolves a merge conflict ([`conflict_prompt`]).
    Conflict,
    /// The same provider entry resumes after waiting for a usage-limit reset
    /// ([`limit_resume_prompt`]).
    UsageLimit,
    /// Another provider entry takes over, or the run continues after a failure
    /// ([`continue_takeover_prompt`]).
    Takeover {
        /// Provider that stopped.
        previous: ProviderId,
        /// Why it stopped.
        kind: FailureKind,
    },
    /// A failed, stopped, or left-behind run is retried in its earlier chat
    /// ([`resume_prompt`]).
    Retry {
        /// Why the earlier run ended.
        reason: &'a str,
    },
    /// The existing chat never received its opening workflow prompt, so send the full workflow
    /// prompt into it.
    Fresh(NewChat<'a>),
}

impl ContinueChat<'_> {
    /// Formats the continuation prompt for `ctx` (using `workflow` when the chat is still empty).
    pub fn prompt(self, ctx: &PromptContext<'_>, workflow: &str) -> String {
        match self {
            Self::Conflict => conflict_prompt(ctx),
            Self::UsageLimit => limit_resume_prompt(ctx),
            Self::Takeover { previous, kind } => {
                continue_takeover_prompt(previous.display_name(), kind.label(), ctx)
            }
            Self::Retry { reason } => resume_prompt(reason, ctx),
            Self::Fresh(new) => new.prompt(workflow),
        }
    }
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

const fn new_chat<'a>(facts: &StartFacts<'a>) -> NewChat<'a> {
    match (facts.last_failure, facts.interrupted, facts.retry_reason) {
        (Some((previous, kind)), _, _) => NewChat::Takeover { previous, kind },
        (None, Some((previous, kind)), retry_reason) => NewChat::Interrupted {
            previous,
            kind,
            retry_reason,
        },
        (None, None, Some(reason)) => NewChat::Retry { reason },
        (None, None, None) => NewChat::Workflow,
    }
}

/// Decides how the agent of a provider entry starts.
pub const fn plan_chat_start<'a>(facts: &StartFacts<'a>) -> ChatStart<'a> {
    if let Some(chat_id) = facts.existing_chat {
        let prompt = if facts.conflict {
            ContinueChat::Conflict
        } else if facts.chat_is_empty {
            ContinueChat::Fresh(new_chat(facts))
        } else if let Some((previous, kind)) = facts.interrupted {
            if facts.same_entry && matches!(kind, FailureKind::UsageLimit) {
                ContinueChat::UsageLimit
            } else {
                ContinueChat::Takeover { previous, kind }
            }
        } else if let Some(reason) = facts.retry_reason {
            ContinueChat::Retry { reason }
        } else {
            ContinueChat::Retry {
                reason: RETAINED_REASON,
            }
        };
        return ChatStart::Continue { chat_id, prompt };
    }
    ChatStart::New(new_chat(facts))
}

#[cfg(test)]
mod tests;
