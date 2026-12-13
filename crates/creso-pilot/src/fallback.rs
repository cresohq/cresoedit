//! Provider fallback and retry timing.

use std::time::Duration;

use creso_agents::is_usage_limit_error;

/// Shortest wait before retrying, even when a reset time is about to pass.
const MIN_RETRY_SECS: u64 = 60;
/// Margin after a reported usage reset before trying again.
const RESET_MARGIN_SECS: u64 = 30;

/// Why a provider could not finish an issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// Usage or rate limit reached.
    UsageLimit,
    /// Not signed in / authentication failed.
    NotSignedIn,
    /// CLI missing or disabled.
    Unavailable,
    /// Crash, exit, or protocol error.
    Crashed,
}

impl FailureKind {
    /// Short label for the results list.
    pub const fn label(self) -> &'static str {
        match self {
            Self::UsageLimit => "usage limit reached",
            Self::NotSignedIn => "not signed in",
            Self::Unavailable => "not available",
            Self::Crashed => "stopped unexpectedly",
        }
    }
}

/// Classifies an agent error message.
pub fn classify_failure(message: &str) -> FailureKind {
    let lower = message.to_ascii_lowercase();
    let any = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));
    // Status codes only count as whole words, not inside paths or line numbers.
    let code = |code: &str| {
        lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|token| token == code)
    };
    // Same detection as ordinary chats, so every CLI's wording (e.g. Claude's "You've hit your
    // limit") counts.
    if is_usage_limit_error(message) {
        FailureKind::UsageLimit
    } else if code("401")
        || any(&[
            "not logged in",
            "not signed in",
            "please log in",
            "log in to",
            "login required",
            "unauthorized",
            "authentication failed",
            "authentication required",
        ])
    {
        FailureKind::NotSignedIn
    } else if any(&["not installed", "is disabled", "no such file"]) {
        FailureKind::Unavailable
    } else {
        FailureKind::Crashed
    }
}

/// Whether a provider can be started right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderAvailability {
    /// Ready to run.
    Available,
    /// Known to be limited until this Unix time.
    LimitedUntil(u64),
    /// Not usable (missing CLI, disabled, failed this round).
    Unavailable,
}

/// Index of the first available provider at or after `from`.
pub fn first_available(
    availability: &[ProviderAvailability],
    from: usize,
    now: u64,
) -> Option<usize> {
    availability
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, state)| match state {
            ProviderAvailability::Available => true,
            ProviderAvailability::LimitedUntil(until) => *until <= now,
            ProviderAvailability::Unavailable => false,
        })
        .map(|(index, _)| index)
}

/// How long to wait when no provider is available.
///
/// When every provider is limited with a known reset time, waits until the earliest reset (plus
/// a small margin). Otherwise it waits for the configured interval.
pub fn retry_delay(
    availability: &[ProviderAvailability],
    now: u64,
    interval_secs: u64,
) -> Duration {
    let interval = interval_secs.max(MIN_RETRY_SECS);
    let mut earliest: Option<u64> = None;
    for state in availability {
        match state {
            ProviderAvailability::LimitedUntil(until) => {
                earliest = Some(earliest.map_or(*until, |e| e.min(*until)));
            }
            ProviderAvailability::Available | ProviderAvailability::Unavailable => {
                return Duration::from_secs(interval);
            }
        }
    }
    let secs = earliest.map_or(interval, |reset| {
        reset
            .saturating_sub(now)
            .saturating_add(RESET_MARGIN_SECS)
            .max(MIN_RETRY_SECS)
    });
    Duration::from_secs(secs)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        FailureKind, ProviderAvailability as P, classify_failure, first_available, retry_delay,
    };

    #[test]
    fn classifies_common_provider_errors() {
        assert_eq!(
            classify_failure("You've hit your usage limit."),
            FailureKind::UsageLimit
        );
        assert_eq!(
            classify_failure("HTTP 429 Too Many Requests"),
            FailureKind::UsageLimit
        );
        assert_eq!(
            classify_failure("You've hit your limit · resets 5pm (Europe/Berlin)"),
            FailureKind::UsageLimit
        );
        assert_eq!(
            classify_failure("Please log in first"),
            FailureKind::NotSignedIn
        );
        assert_eq!(
            classify_failure("Codex CLI is not installed yet"),
            FailureKind::Unavailable
        );
        assert_eq!(classify_failure("broken pipe"), FailureKind::Crashed);
        assert_eq!(
            classify_failure("panic at src/foo.rs:1429"),
            FailureKind::Crashed
        );
        assert_eq!(
            classify_failure("closing the dialog in 5s"),
            FailureKind::Crashed
        );
        assert_eq!(classify_failure("status 401"), FailureKind::NotSignedIn);
    }

    #[test]
    fn picks_the_next_usable_provider() {
        let list = [P::Unavailable, P::LimitedUntil(200), P::Available];
        assert_eq!(first_available(&list, 0, 100), Some(2));
        assert_eq!(first_available(&list, 0, 300), Some(1));
        assert_eq!(first_available(&list, 3, 300), None);
        assert_eq!(first_available(&[], 0, 0), None);
    }

    #[test]
    fn waits_for_the_earliest_known_reset() {
        let list = [P::LimitedUntil(1_000), P::LimitedUntil(700)];
        assert_eq!(retry_delay(&list, 100, 300), Duration::from_secs(630));
        // Reset in the past: still wait at least a minute.
        assert_eq!(retry_delay(&list, 5_000, 300), Duration::from_secs(60));
    }

    #[test]
    fn unknown_reasons_use_the_interval() {
        let list = [P::LimitedUntil(10_000), P::Unavailable];
        assert_eq!(retry_delay(&list, 0, 300), Duration::from_secs(300));
        assert_eq!(retry_delay(&[], 0, 10), Duration::from_secs(60));
    }
}
