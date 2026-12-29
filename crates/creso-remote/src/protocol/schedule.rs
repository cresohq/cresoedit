//! Planning a prompt for later from the Remote Companion (`POST .../scheduled`).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{MentionError, PromptMentions};
use crate::reply::Reply;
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
    /// Files and skills the user picked for the message.
    #[serde(flatten)]
    pub mentions: PromptMentions,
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
        if text.is_empty() && self.mentions.is_empty() {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SchedulePromptError {
    /// The chat is gone or archived.
    Missing,
    /// Planned messages are turned off in Settings → Agents.
    Disabled,
    /// The message text is empty.
    Empty,
    /// The send time is in the past or too far ahead.
    InvalidTime,
    /// A file or skill cannot go with the message.
    Mention(MentionError),
}

impl SchedulePromptError {
    /// Message shown on the phone.
    #[must_use]
    pub fn message(&self) -> String {
        let message = match self {
            Self::Missing => "This chat is no longer open.",
            Self::Disabled => "Planned messages are turned off in CresoEdit (Settings → Agents).",
            Self::Empty => "Add a message before planning it.",
            Self::InvalidTime => "Pick a time within the next week.",
            Self::Mention(err) => return err.message(),
        };
        message.to_owned()
    }
}

/// A pending HTTP response for a planned prompt, carried with the desktop command.
pub type SchedulePromptReply = Reply<Result<(), SchedulePromptError>>;

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str, send_at_secs: u64) -> SchedulePromptRequest {
        SchedulePromptRequest {
            text: text.to_owned(),
            send_at_secs,
            mentions: PromptMentions::default(),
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
