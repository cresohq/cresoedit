//! Pure usage-limit detection, reset-time parsing, and auto-continue decision logic.
//!
//! Used by ordinary agent chats (desktop and Remote Companion) and non-Pilot unattended runs
//! to wait until a known quota reset time and send a plain `continue` prompt in the same chat.

mod clock;
mod parse;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

use super::UsageSnapshot;

pub use parse::parse_reset_time_from_text;

/// Prompt sent automatically into the same chat once its usage limit resets.
pub const USAGE_LIMIT_CONTINUE_PROMPT: &str = "continue";

/// Safety margin added after a reported reset time before sending `continue`.
pub const USAGE_LIMIT_RESET_MARGIN_SECS: u64 = 30;

/// Minimum wait before sending `continue` when a parsed reset timestamp is imminent.
pub const USAGE_LIMIT_MIN_WAIT_SECS: u64 = 15;

/// Maximum future horizon accepted for a usage-limit reset (14 days).
pub const USAGE_LIMIT_MAX_WAIT_SECS: u64 = 14 * 24 * 3600;

/// Tolerance for an explicit timestamp that just passed due to clock skew (60 seconds).
pub(super) const PAST_TIMESTAMP_SKEW_SECS: u64 = 60;

/// Maximum character length of a standalone assistant reply treated as a usage-limit notice.
const MAX_NOTICE_PARAGRAPH_CHARS: usize = 320;

/// How a turn ended, as input to [`decide_usage_limit_continue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageLimitTurnInput<'a> {
    /// The turn ended with a protocol or CLI error message.
    Error {
        /// Error text reported by the provider or CLI.
        error: &'a str,
        /// Last non-empty assistant reply in the chat, if any.
        last_assistant_text: Option<&'a str>,
    },
    /// The turn finished without a protocol error; only explicit standalone usage-limit notices
    /// in the last assistant reply trigger auto-continue.
    Completed {
        /// Last non-empty assistant reply in the chat.
        last_assistant_text: &'a str,
    },
}

/// Where the quota reset time came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ResetTimeSource {
    /// Provider quota telemetry (`UsageSnapshot::exhausted_until`).
    UsageSnapshot,
    /// Parsed from the provider error message or last assistant reply.
    MessageText,
    /// The fullest quota window, which was nearly but not fully used in the last report
    /// (`UsageSnapshot::nearly_exhausted_until`).
    NearlyFullWindow,
}

/// Scheduled automatic `continue` waiting for a usage limit to reset.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingUsageLimitContinue {
    /// Wall-clock instant when `continue` will be sent (reset time plus safety margin).
    pub send_at: SystemTime,
    /// Where the reset time was obtained from.
    pub source: ResetTimeSource,
}

impl PendingUsageLimitContinue {
    /// `send_at` expressed as whole Unix epoch seconds.
    #[must_use]
    pub fn send_at_secs(&self) -> Option<u64> {
        self.send_at
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|dur| dur.as_secs())
    }
}

/// Decision produced by [`decide_usage_limit_continue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageLimitDecision {
    /// Not a usage-limit stop (or the feature is disabled): keep normal behavior.
    Ignore,
    /// Hit a usage limit, but neither telemetry nor text gave a usable reset time.
    GiveUpNoResetTime,
    /// Hit a usage limit with a known reset time: wait until `send_at` and send `continue`.
    Wait(PendingUsageLimitContinue),
}

/// Returns `true` when an error message describes a usage- or rate-limit failure.
#[must_use]
pub fn is_usage_limit_error(message: &str) -> bool {
    const NEEDLES: &[&str] = &[
        "usage limit",
        "usage_limit",
        "rate limit",
        "rate_limit",
        "quota exceeded",
        "exceeded your quota",
        "quota reached",
        "individual quota",
        "too many requests",
        "limit reached",
        "hit your limit",
        "reached your limit",
        "hit your 5-hour",
        "reached your 5-hour",
        "hit your weekly",
        "reached your weekly",
        "out of credits",
        "resource_exhausted",
    ];
    let lower = message.to_ascii_lowercase();
    let has_code_429 = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| token == "429");
    has_code_429 || NEEDLES.iter().any(|needle| lower.contains(needle))
}

/// Extracts a standalone usage-limit notice from the end of an assistant reply, or `None` when
/// the reply looks like normal conversation/code.
#[must_use]
pub fn extract_usage_limit_notice(assistant_text: &str) -> Option<&str> {
    const LEADING_NOTICES: &[&str] = &[
        "claude ai usage limit reached",
        "individual quota reached",
        "quota reached",
        "usage limit reached",
        "usage limit exceeded",
        "rate limit reached",
        "rate limit exceeded",
        "quota exceeded",
        "exceeded your quota",
        "out of credits",
        "too many requests",
        "http 429",
        "error 429",
        "429 ",
    ];
    const PERSONAL_PREFIXES: &[&str] = &[
        "you've hit your",
        "you have hit your",
        "you've reached your",
        "you have reached your",
        "you've exceeded your",
        "you have exceeded your",
        "hit your usage limit",
        "hit your rate limit",
        "reached your usage limit",
        "reached your rate limit",
    ];
    let paragraph = last_non_empty_paragraph(assistant_text)?;
    if paragraph.chars().count() > MAX_NOTICE_PARAGRAPH_CHARS || paragraph.contains("```") {
        return None;
    }
    let lower = strip_leading_notice_marker(paragraph).to_ascii_lowercase();
    let hit_personal_limit = PERSONAL_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
        && (lower.contains("limit") || lower.contains("quota"));

    let starts_with_notice = LEADING_NOTICES
        .iter()
        .any(|prefix| lower.starts_with(prefix));

    (hit_personal_limit || starts_with_notice).then_some(paragraph)
}

fn strip_leading_notice_marker(text: &str) -> &str {
    text.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '⚠' | '\u{FE0F}' | '⛔' | '🚫' | '❌' | '✖')
    })
}

fn last_non_empty_paragraph(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut para_start = 0;
    let mut offset = 0;
    for line in trimmed.split_inclusive('\n') {
        if line.trim().is_empty() {
            para_start = offset + line.len();
        }
        offset += line.len();
    }
    trimmed
        .get(para_start..)
        .map(str::trim)
        .filter(|part| !part.is_empty())
}

/// Resolves the quota reset time (Unix seconds) and its source.
///
/// Order:
/// 1. Future `usage.exhausted_until()` from provider telemetry.
/// 2. Parsed reset time from `primary_text` (e.g. error message or standalone limit notice).
/// 3. Parsed reset time from `fallback_text` (e.g. last assistant reply after an error).
/// 4. The reset of a nearly full window: Codex can refuse a turn ("out of credits") while its last
///    report still says 98 %.
#[must_use]
pub fn resolve_reset_time(
    usage: &UsageSnapshot,
    primary_text: &str,
    fallback_text: Option<&str>,
    now: &ZonedDateTime,
) -> Option<(u64, ResetTimeSource)> {
    let now_secs = now_unix_secs(now)?;
    if let Some(until) = usage.exhausted_until()
        && until > now_secs
        && until <= now_secs.saturating_add(USAGE_LIMIT_MAX_WAIT_SECS)
    {
        return Some((until, ResetTimeSource::UsageSnapshot));
    }
    if let Some(until) = parse_reset_time_from_text(primary_text, now) {
        return Some((until, ResetTimeSource::MessageText));
    }
    if let Some(fallback) = fallback_text
        && let Some(until) = parse_reset_time_from_text(fallback, now)
    {
        return Some((until, ResetTimeSource::MessageText));
    }
    usage
        .nearly_exhausted_until(now_secs)
        .filter(|until| *until <= now_secs.saturating_add(USAGE_LIMIT_MAX_WAIT_SECS))
        .map(|until| (until, ResetTimeSource::NearlyFullWindow))
}

/// Decides whether a finished or errored turn should wait and auto-send `continue`.
#[must_use]
pub fn decide_usage_limit_continue(
    enabled: bool,
    input: UsageLimitTurnInput<'_>,
    usage: &UsageSnapshot,
    now: &ZonedDateTime,
) -> UsageLimitDecision {
    if !enabled {
        return UsageLimitDecision::Ignore;
    }
    let Some(now_secs) = now_unix_secs(now) else {
        return UsageLimitDecision::Ignore;
    };

    let (primary_text, fallback_text) = match input {
        UsageLimitTurnInput::Error {
            error,
            last_assistant_text,
        } => {
            if !is_usage_limit_error(error) {
                return UsageLimitDecision::Ignore;
            }
            (error, last_assistant_text)
        }
        UsageLimitTurnInput::Completed {
            last_assistant_text,
        } => {
            let Some(notice) = extract_usage_limit_notice(last_assistant_text) else {
                return UsageLimitDecision::Ignore;
            };
            (notice, None)
        }
    };

    let Some((reset_secs, source)) = resolve_reset_time(usage, primary_text, fallback_text, now)
    else {
        return UsageLimitDecision::GiveUpNoResetTime;
    };

    let send_secs = reset_secs
        .saturating_add(USAGE_LIMIT_RESET_MARGIN_SECS)
        .max(now_secs.saturating_add(USAGE_LIMIT_MIN_WAIT_SECS));
    UsageLimitDecision::Wait(PendingUsageLimitContinue {
        send_at: UNIX_EPOCH + Duration::from_secs(send_secs),
        source,
    })
}

/// `time` on the clock and in the time zone of this computer.
#[must_use]
pub fn local_time(time: SystemTime) -> ZonedDateTime {
    Timestamp::try_from(time)
        .unwrap_or_default()
        .to_zoned_datetime(TimeZone::system())
}

pub(super) fn now_unix_secs(now: &ZonedDateTime) -> Option<u64> {
    u64::try_from(now.timestamp().as_second()).ok()
}

pub(super) const fn is_valid_reset_epoch(target_secs: u64, now_secs: u64) -> bool {
    target_secs >= now_secs.saturating_sub(PAST_TIMESTAMP_SKEW_SECS)
        && target_secs <= now_secs.saturating_add(USAGE_LIMIT_MAX_WAIT_SECS)
}

#[cfg(test)]
mod tests;
