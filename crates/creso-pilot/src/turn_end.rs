//! How the Pilot reads the end of an agent turn.
//!
//! A usage limit has to be recognised however the CLI reports it (an error, or a short notice as
//! the last reply of a turn that otherwise ended normally), and its reset time is taken from the
//! provider's telemetry or parsed from that text. Only then is the chat kept and continued once
//! the limit resets, instead of the next round opening a new chat.

use creso_agents::{extract_usage_limit_notice, parse_reset_time_from_text};
use jiff::ZonedDateTime;

use crate::fallback::{FailureKind, classify_failure};

/// What the runner knows when an agent turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnFacts<'a> {
    /// The turn ended without an error.
    pub ok: bool,
    /// Error the provider reported, if any.
    pub error: Option<&'a str>,
    /// Last non-empty assistant reply of the chat.
    pub final_text: &'a str,
    /// Reset time from the provider's quota telemetry (Unix seconds), if known.
    pub limited_until: Option<u64>,
}

/// How the Pilot handles the end of a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnVerdict {
    /// The agent finished its run.
    Finished,
    /// The provider stopped before the run was done.
    Failed {
        /// Why it stopped.
        kind: FailureKind,
        /// The text that explains it (for the log).
        message: String,
        /// When a usage limit resets (Unix seconds, in the future), if known.
        limited_until: Option<u64>,
    },
}

/// Judges the end of a turn at `now`.
pub fn judge_turn(facts: &TurnFacts<'_>, now: &ZonedDateTime) -> TurnVerdict {
    let notice = extract_usage_limit_notice(facts.final_text);
    let (kind, message) = match (facts.ok, notice) {
        (true, None) => return TurnVerdict::Finished,
        // The CLI printed its limit as the last reply and ended the turn normally.
        (true, Some(notice)) => (FailureKind::UsageLimit, notice),
        (false, _) => {
            let error = facts.error.unwrap_or_default();
            match (classify_failure(error), notice) {
                // A generic error whose last reply is the limit notice.
                (FailureKind::Crashed, Some(notice)) => (FailureKind::UsageLimit, notice),
                (kind, _) => (kind, error),
            }
        }
    };
    let limited_until = (kind == FailureKind::UsageLimit)
        .then(|| reset_time(facts, message, now))
        .flatten();
    TurnVerdict::Failed {
        kind,
        message: message.to_owned(),
        limited_until,
    }
}

/// Future reset time: telemetry first, then the limit text, then the last reply.
fn reset_time(facts: &TurnFacts<'_>, message: &str, now: &ZonedDateTime) -> Option<u64> {
    let now_secs = u64::try_from(now.timestamp().as_second()).ok()?;
    facts
        .limited_until
        .filter(|until| *until > now_secs)
        .or_else(|| parse_reset_time_from_text(message, now))
        .or_else(|| parse_reset_time_from_text(facts.final_text, now))
        .filter(|until| *until > now_secs)
}

#[cfg(test)]
mod tests;
