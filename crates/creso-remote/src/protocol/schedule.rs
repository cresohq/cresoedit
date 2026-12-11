//! Planning a prompt for later from the Remote Companion (`POST .../scheduled`).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How far in the past a requested send time may lie (clock skew between phone and host). Such
/// a message is sent on the host's next one-second tick.
const PAST_TOLERANCE: Duration = Duration::from_secs(60);
/// Latest accepted send time, counted from now. The phone picks the next occurrence of a time
/// of day, so a week leaves room for any clock or time zone difference.
const MAX_AHEAD: Duration = Duration::from_hours(7 * 24);

/// Request payload for `POST /api/v1/workspaces/{ws}/chats/{chat}/scheduled`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchedulePromptRequest {
    /// Message text to send later.
    pub text: String,
    /// Absolute UNIX timestamp (seconds) when the host should send it.
    pub send_at_secs: u64,
}

impl SchedulePromptRequest {
    /// Returns the trimmed text and the send time, or why the host would reject them.
    ///
    /// # Errors
    ///
    /// [`SchedulePromptError::Empty`] for blank text, [`SchedulePromptError::InvalidTime`] for
    /// a time more than a minute in the past or more than a week ahead of `now`.
    pub fn validate(&self, now: SystemTime) -> Result<(String, SystemTime), SchedulePromptError> {
        let text = self.text.trim();
        if text.is_empty() {
            return Err(SchedulePromptError::Empty);
        }
        let send_at = UNIX_EPOCH
            .checked_add(Duration::from_secs(self.send_at_secs))
            .ok_or(SchedulePromptError::InvalidTime)?;
        let earliest = now.checked_sub(PAST_TOLERANCE).unwrap_or(UNIX_EPOCH);
        let latest = now.checked_add(MAX_AHEAD).unwrap_or(now);
        if send_at < earliest || send_at > latest {
            return Err(SchedulePromptError::InvalidTime);
        }
        Ok((text.to_owned(), send_at))
    }
}

/// Reasons the host rejects a planned prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulePromptError {
    /// The chat is gone or archived.
    Missing,
    /// Planned messages are turned off in Settings → Agents.
    Disabled,
    /// The message text is empty.
    Empty,
    /// The send time is in the past or too far ahead.
    InvalidTime,
}

impl SchedulePromptError {
    /// Message shown on the phone.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Missing => "This chat is no longer open.",
            Self::Disabled => "Planned messages are turned off in CresoEdit (Settings → Agents).",
            Self::Empty => "Add a message before planning it.",
            Self::InvalidTime => "Pick a time within the next week.",
        }
    }
}

/// A pending HTTP response for a planned prompt, carried with the desktop command.
#[derive(Debug, Clone)]
pub struct SchedulePromptReply(async_channel::Sender<Result<(), SchedulePromptError>>);

impl SchedulePromptReply {
    pub(crate) fn new() -> (
        Self,
        async_channel::Receiver<Result<(), SchedulePromptError>>,
    ) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Plans the prompt and returns the result to the waiting client, if still connected.
    pub fn respond_with(self, apply: impl FnOnce() -> Result<(), SchedulePromptError>) {
        if !self.0.is_closed() {
            let _ = self.0.try_send(apply());
        }
    }
}

impl PartialEq for SchedulePromptReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for SchedulePromptReply {}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str, send_at_secs: u64) -> SchedulePromptRequest {
        SchedulePromptRequest {
            text: text.to_owned(),
            send_at_secs,
        }
    }

    #[test]
    fn accepts_trimmed_text_within_the_next_week() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert_eq!(
            request("  later  ", 1_000_600).validate(now),
            Ok((
                String::from("later"),
                UNIX_EPOCH + Duration::from_secs(1_000_600)
            ))
        );
        // Up to a minute of clock skew still sends right away.
        assert!(request("now", 999_940).validate(now).is_ok());
        let week = 7 * 24 * 60 * 60;
        assert!(request("a week", 1_000_000 + week).validate(now).is_ok());
    }

    #[test]
    fn rejects_empty_text_and_out_of_range_times() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert_eq!(
            request("  ", 1_000_600).validate(now),
            Err(SchedulePromptError::Empty)
        );
        assert_eq!(
            request("past", 999_939).validate(now),
            Err(SchedulePromptError::InvalidTime)
        );
        let too_far = 1_000_001 + 7 * 24 * 60 * 60;
        assert_eq!(
            request("far", too_far).validate(now),
            Err(SchedulePromptError::InvalidTime)
        );
        assert_eq!(
            request("overflow", u64::MAX).validate(now),
            Err(SchedulePromptError::InvalidTime)
        );
    }
}
