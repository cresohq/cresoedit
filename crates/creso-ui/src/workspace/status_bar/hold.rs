//! A status notice the user must see that the messages of the work it starts would replace at
//! once: "This project formats without its prettier config" is followed by the format and the
//! (auto)save of the same document within milliseconds.

use std::time::{Duration, Instant};

/// How long a held notice stays over format and save messages.
pub(in crate::workspace) const HOLD: Duration = Duration::from_secs(8);

/// Until when a notice shown at `now` is held.
pub(in crate::workspace) fn held_until(now: Instant) -> Option<Instant> {
    now.checked_add(HOLD)
}

/// Whether a notice held until `until` still wins over a format or save message at `now`.
pub(in crate::workspace) fn is_held(until: Option<Instant>, now: Instant) -> bool {
    until.is_some_and(|until| now < until)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{HOLD, held_until, is_held};

    #[test]
    fn a_held_notice_wins_until_the_hold_ends() {
        let shown = Instant::now();
        let until = held_until(shown);
        assert!(is_held(until, shown));
        assert!(is_held(until, shown + Duration::from_millis(7_999)));
        assert!(!is_held(until, shown + HOLD));
    }

    #[test]
    fn a_notice_without_hold_is_replaced() {
        assert!(!is_held(None, Instant::now()));
    }
}
