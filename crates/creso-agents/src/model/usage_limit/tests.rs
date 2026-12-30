use std::error::Error;
use std::time::{Duration, UNIX_EPOCH};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

use super::*;
use crate::{UsageSnapshot, UsageWindow};

fn fixed_now(
    year: i16,
    month: i8,
    day: i8,
    hour: i8,
    minute: i8,
    tz_name: &str,
) -> Result<ZonedDateTime, Box<dyn Error>> {
    let tz = TimeZone::get(tz_name)?;
    let dt = Date::new(year, month, day)?.at(hour, minute, 0, 0);
    Ok(dt.to_zoned_datetime(tz)?)
}

fn unix_secs(zdt: &ZonedDateTime) -> Result<u64, Box<dyn Error>> {
    Ok(u64::try_from(zdt.timestamp().as_second())?)
}

#[test]
fn detects_usage_limit_errors_without_matching_other_failures() {
    for msg in [
        "You've hit your usage limit.",
        "You've hit your limit · resets 5pm (Europe/Berlin)",
        "HTTP 429 Too Many Requests",
        "rate_limit_exceeded: try again in 5 minutes",
        "Rate limit reached for model",
        "Quota exceeded for this account",
        "Out of credits until next cycle",
        "RESOURCE_EXHAUSTED: quota",
    ] {
        assert!(is_usage_limit_error(msg), "expected usage limit: {msg}");
    }

    for msg in [
        "Please log in first",
        "HTTP 401 Unauthorized",
        "Codex CLI is not installed yet",
        "Connection reset by peer",
        "broken pipe",
        "panic at src/foo.rs:1429",
        "Network timeout while calling API",
    ] {
        assert!(!is_usage_limit_error(msg), "unexpected usage limit: {msg}");
    }
}

#[test]
fn extracts_standalone_limit_notices_and_ignores_normal_prose() {
    assert_eq!(
        extract_usage_limit_notice("You've hit your limit · resets 5pm (Europe/Berlin)"),
        Some("You've hit your limit · resets 5pm (Europe/Berlin)")
    );
    assert_eq!(
        extract_usage_limit_notice(
            "I updated the parser and ran the tests.\n\nYou've hit your limit · resets 5pm (Europe/Berlin)"
        ),
        Some("You've hit your limit · resets 5pm (Europe/Berlin)")
    );
    assert_eq!(
        extract_usage_limit_notice("Claude AI usage limit reached|1797000000"),
        Some("Claude AI usage limit reached|1797000000")
    );

    // Normal replies discussing rate limits or containing code must not trigger.
    assert_eq!(
        extract_usage_limit_notice(
            "Done! I implemented usage limit parsing and tested resets at 5pm."
        ),
        None
    );
    assert_eq!(
        extract_usage_limit_notice(
            "```rust\nassert!(is_usage_limit_error(\"You've hit your limit · resets 5pm\"));\n```"
        ),
        None
    );
    assert_eq!(
        extract_usage_limit_notice("The API returns Too Many Requests; retry after 60 seconds."),
        None
    );
    assert_eq!(
        extract_usage_limit_notice("Rate limit exceeded. Try again in 15 minutes."),
        Some("Rate limit exceeded. Try again in 15 minutes.")
    );
}

#[test]
fn parses_claude_and_common_clock_time_phrasings() -> Result<(), Box<dyn Error>> {
    // 2026-12-11 11:00 Europe/Berlin (CET = UTC+1)
    let now = fixed_now(2026, 12, 11, 11, 0, "Europe/Berlin")?;

    // Claude Code format with IANA timezone, later today
    let expected_5pm = unix_secs(&fixed_now(2026, 12, 11, 17, 0, "Europe/Berlin")?)?;
    assert_eq!(
        parse_reset_time_from_text("You've hit your limit · resets 5pm (Europe/Berlin)", &now),
        Some(expected_5pm)
    );

    // Try again at 3:45 PM (uses local timezone of `now`)
    let expected_345pm = unix_secs(&fixed_now(2026, 12, 11, 15, 45, "Europe/Berlin")?)?;
    assert_eq!(
        parse_reset_time_from_text("You've hit your usage limit. Try again at 3:45 PM.", &now),
        Some(expected_345pm)
    );

    // Earlier clock time today rolls over to tomorrow
    let expected_tomorrow_9am = unix_secs(&fixed_now(2026, 12, 12, 9, 0, "Europe/Berlin")?)?;
    assert_eq!(
        parse_reset_time_from_text("Rate limit reached. Resets at 09:00.", &now),
        Some(expected_tomorrow_9am)
    );

    // Explicit "tomorrow at 9:00 AM"
    assert_eq!(
        parse_reset_time_from_text("Limit reached. Try again tomorrow at 9:00 AM.", &now),
        Some(expected_tomorrow_9am)
    );

    // Explicit timezone abbreviation (UTC)
    let expected_17_utc = unix_secs(&fixed_now(2026, 12, 11, 17, 0, "UTC")?)?;
    assert_eq!(
        parse_reset_time_from_text("Usage limit reached. Resets at 17:00 UTC.", &now),
        Some(expected_17_utc)
    );

    // 12am (midnight next day) and 12pm (noon today)
    let expected_noon = unix_secs(&fixed_now(2026, 12, 11, 12, 0, "Europe/Berlin")?)?;
    let expected_midnight = unix_secs(&fixed_now(2026, 12, 12, 0, 0, "Europe/Berlin")?)?;
    assert_eq!(
        parse_reset_time_from_text("Resets at 12pm", &now),
        Some(expected_noon)
    );
    assert_eq!(
        parse_reset_time_from_text("Resets at 12am", &now),
        Some(expected_midnight)
    );

    // Sentence-ending periods on inline am/pm and dotted abbreviated dates
    assert_eq!(
        parse_reset_time_from_text("You've hit your usage limit. Resets at 5pm.", &now),
        Some(expected_5pm)
    );
    assert_eq!(
        parse_reset_time_from_text("Try again at 3:45pm.", &now),
        Some(expected_345pm)
    );
    let expected_dec15_530pm = unix_secs(&fixed_now(2026, 12, 15, 17, 30, "UTC")?)?;
    assert_eq!(
        parse_reset_time_from_text("Resets Dec. 15, 5:30pm (UTC).", &now),
        Some(expected_dec15_530pm)
    );
    let expected_dec15_17 = unix_secs(&fixed_now(2026, 12, 15, 17, 0, "UTC")?)?;
    assert_eq!(
        parse_reset_time_from_text("Resets 15. Dec at 17:00 UTC.", &now),
        Some(expected_dec15_17)
    );

    Ok(())
}

#[test]
fn parses_dates_timezones_iso_epochs_and_relative_durations() -> Result<(), Box<dyn Error>> {
    // 2026-12-11 11:00 UTC
    let now = fixed_now(2026, 12, 11, 11, 0, "UTC")?;
    let now_secs = unix_secs(&now)?;

    // Month Day + time + IANA timezone
    let expected_dec13_ny = unix_secs(&fixed_now(2026, 12, 13, 17, 30, "America/New_York")?)?;
    assert_eq!(
        parse_reset_time_from_text(
            "You've hit your limit · resets Dec 13, 5:30pm (America/New_York)",
            &now
        ),
        Some(expected_dec13_ny)
    );

    // Day Month + 24h + UTC
    let expected_dec14 = unix_secs(&fixed_now(2026, 12, 14, 14, 0, "UTC")?)?;
    assert_eq!(
        parse_reset_time_from_text("Try again on 14 Dec at 14:00 UTC.", &now),
        Some(expected_dec14)
    );

    // ISO-8601 UTC, fixed offset, after non-ASCII punctuation, and skipping log-prefix timestamps
    let expected_iso = unix_secs(&fixed_now(2026, 12, 11, 15, 30, "UTC")?)?;
    assert_eq!(
        parse_reset_time_from_text("Rate limit reached. Resets at 2026-12-11T15:30:00Z.", &now),
        Some(expected_iso)
    );
    assert_eq!(
        parse_reset_time_from_text(
            "You've hit your limit · resets at 2026-12-11T15:30:00Z",
            &now
        ),
        Some(expected_iso)
    );
    assert_eq!(
        parse_reset_time_from_text(
            "2026-12-11T11:00:00Z ERROR: Usage limit reached. Resets at 2026-12-11T15:30:00Z",
            &now
        ),
        Some(expected_iso)
    );
    assert_eq!(
        parse_reset_time_from_text("2026-12-11T11:00:00Z ERROR: Usage limit reached", &now),
        None
    );
    assert_eq!(
        parse_reset_time_from_text(
            "Rate limit reached. Resets at 2026-12-11T17:30:00+02:00",
            &now
        ),
        Some(expected_iso)
    );

    // Pipe-delimited epoch seconds and milliseconds
    let future_epoch = now_secs + 3600;
    assert_eq!(
        parse_reset_time_from_text(
            &format!("Claude AI usage limit reached|{future_epoch}"),
            &now
        ),
        Some(future_epoch)
    );
    assert_eq!(
        parse_reset_time_from_text(
            &format!("Claude AI usage limit reached|{future_epoch}000"),
            &now
        ),
        Some(future_epoch)
    );

    // Relative durations
    assert_eq!(
        parse_reset_time_from_text("Rate limit reached. Try again in 45 minutes.", &now),
        Some(now_secs + 45 * 60)
    );
    assert_eq!(
        parse_reset_time_from_text(
            "Usage limit exceeded. Resets in 2 hours and 15 minutes.",
            &now
        ),
        Some(now_secs + 2 * 3600 + 15 * 60)
    );
    assert_eq!(
        parse_reset_time_from_text("HTTP 429: retry after 90s", &now),
        Some(now_secs + 90)
    );
    assert_eq!(
        parse_reset_time_from_text("Quota exhausted. Available again in 1h30m.", &now),
        Some(now_secs + 5400)
    );

    // Year rollover (Dec 30 -> Jan 2)
    let dec30 = fixed_now(2026, 12, 30, 18, 0, "UTC")?;
    let jan2 = unix_secs(&fixed_now(2027, 1, 2, 10, 0, "UTC")?)?;
    assert_eq!(
        parse_reset_time_from_text("Resets Jan 2 at 10am UTC", &dec30),
        Some(jan2)
    );

    Ok(())
}

#[test]
fn rejects_missing_ambiguous_past_or_too_distant_reset_times() -> Result<(), Box<dyn Error>> {
    let now = fixed_now(2026, 12, 11, 11, 0, "UTC")?;
    for text in [
        "You've hit your usage limit.",
        "Rate limit exceeded. Resets 5.",
        "Try again in 90 days.",
        "Resets at 2020-01-01T00:00:00Z",
        "Claude AI usage limit reached|1500000000",
        "Presets updated at 15:00",
    ] {
        assert_eq!(
            parse_reset_time_from_text(text, &now),
            None,
            "should not parse: {text}"
        );
    }
    Ok(())
}

#[test]
fn resolves_snapshot_before_text_and_ignores_stale_snapshot() -> Result<(), Box<dyn Error>> {
    let now = fixed_now(2026, 12, 11, 11, 0, "UTC")?;
    let now_secs = unix_secs(&now)?;
    let snapshot_reset = now_secs + 1800;

    let usage_fresh = UsageSnapshot {
        quota_windows: vec![UsageWindow {
            label: String::from("5h"),
            used_percent: 100.0,
            reset_at: Some(snapshot_reset.to_string()),
        }],
        ..UsageSnapshot::default()
    };

    // Snapshot takes priority over text.
    assert_eq!(
        resolve_reset_time(
            &usage_fresh,
            "Usage limit reached. Try again in 2 hours.",
            None,
            &now
        ),
        Some((snapshot_reset, ResetTimeSource::UsageSnapshot))
    );

    // Stale snapshot (in the past) falls back to message text.
    let usage_stale = UsageSnapshot {
        quota_windows: vec![UsageWindow {
            label: String::from("5h"),
            used_percent: 100.0,
            reset_at: Some((now_secs - 300).to_string()),
        }],
        ..UsageSnapshot::default()
    };
    assert_eq!(
        resolve_reset_time(
            &usage_stale,
            "Usage limit reached. Try again in 20 minutes.",
            None,
            &now
        ),
        Some((now_secs + 1200, ResetTimeSource::MessageText))
    );

    // Falls back to last assistant reply when error text lacks a reset time.
    assert_eq!(
        resolve_reset_time(
            &UsageSnapshot::default(),
            "HTTP 429 Too Many Requests",
            Some("You've hit your limit · resets 5pm (UTC)"),
            &now
        ),
        Some((
            unix_secs(&fixed_now(2026, 12, 11, 17, 0, "UTC")?)?,
            ResetTimeSource::MessageText
        ))
    );

    Ok(())
}

#[test]
fn an_error_without_a_time_waits_for_the_fullest_nearly_full_window() -> Result<(), Box<dyn Error>>
{
    let now = fixed_now(2026, 12, 30, 17, 34, "UTC")?;
    let secs = unix_secs(&now)?;
    let (soon, later) = (secs + 3000, secs + 500_000);
    // (5h window, weekly window) as (percent, reset), and the reset to wait for.
    let cases = [
        ("weekly low", (98.0, soon), (22.0, later), Some(soon)),
        ("weekly fuller", (91.0, soon), (99.0, later), Some(later)),
        ("equally full", (95.0, soon), (95.0, later), Some(soon)),
        ("5h over", (98.0, secs - 60), (96.0, later), Some(later)),
        ("nothing nearly full", (89.0, soon), (22.0, later), None),
        (
            "too far away",
            (98.0, secs + 15 * 86_400),
            (22.0, later),
            None,
        ),
    ];
    for (name, five_hours, week, expected) in cases {
        let window = |(used_percent, reset): (f32, u64)| UsageWindow {
            label: String::new(),
            used_percent,
            reset_at: Some(reset.to_string()),
        };
        let usage = UsageSnapshot {
            quota_windows: vec![window(five_hours), window(week)],
            ..UsageSnapshot::default()
        };
        // What Codex says to a member of a team without credits.
        let error = "Your workspace is out of credits. Ask your workspace owner to refill in order to continue.";
        assert_eq!(
            resolve_reset_time(&usage, error, None, &now),
            expected.map(|until| (until, ResetTimeSource::NearlyFullWindow)),
            "{name}"
        );
        // A time in the message counts more.
        assert_eq!(
            resolve_reset_time(
                &usage,
                "Usage limit reached. Try again in 20 minutes.",
                None,
                &now
            ),
            Some((secs + 1200, ResetTimeSource::MessageText)),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn decide_handles_setting_disabled_non_usage_errors_and_wait_bounds() -> Result<(), Box<dyn Error>>
{
    let now = fixed_now(2026, 12, 11, 11, 0, "UTC")?;
    let now_secs = unix_secs(&now)?;
    let empty_usage = UsageSnapshot::default();

    // Disabled setting always ignores.
    assert_eq!(
        decide_usage_limit_continue(
            false,
            UsageLimitTurnInput::Error {
                error: "Rate limit reached. Try again in 10 minutes.",
                last_assistant_text: None,
            },
            &empty_usage,
            &now,
        ),
        UsageLimitDecision::Ignore
    );

    // Non-usage error ignores even if it contains a time.
    assert_eq!(
        decide_usage_limit_continue(
            true,
            UsageLimitTurnInput::Error {
                error: "Please log in again. Session expired at 15:00.",
                last_assistant_text: None,
            },
            &empty_usage,
            &now,
        ),
        UsageLimitDecision::Ignore
    );

    // Usage error with no reset time gives up (keeps error-only behavior).
    assert_eq!(
        decide_usage_limit_continue(
            true,
            UsageLimitTurnInput::Error {
                error: "You've hit your usage limit.",
                last_assistant_text: None,
            },
            &empty_usage,
            &now,
        ),
        UsageLimitDecision::GiveUpNoResetTime
    );

    // Usage error with reset time waits until reset + margin.
    let expected_send =
        UNIX_EPOCH + Duration::from_secs(now_secs + 600 + USAGE_LIMIT_RESET_MARGIN_SECS);
    assert_eq!(
        decide_usage_limit_continue(
            true,
            UsageLimitTurnInput::Error {
                error: "Rate limit reached. Try again in 10 minutes.",
                last_assistant_text: None,
            },
            &empty_usage,
            &now,
        ),
        UsageLimitDecision::Wait(PendingUsageLimitContinue {
            send_at: expected_send,
            source: ResetTimeSource::MessageText,
        })
    );
    Ok(())
}

#[test]
fn decide_handles_completed_notices_and_imminent_timestamps() -> Result<(), Box<dyn Error>> {
    let now = fixed_now(2026, 12, 11, 11, 0, "UTC")?;
    let now_secs = unix_secs(&now)?;
    let empty_usage = UsageSnapshot::default();

    // Completed turn with Claude notice arms Wait.
    let expected_5pm = unix_secs(&fixed_now(2026, 12, 11, 17, 0, "UTC")?)?;
    assert_eq!(
        decide_usage_limit_continue(
            true,
            UsageLimitTurnInput::Completed {
                last_assistant_text: "You've hit your limit · resets 5pm (UTC)",
            },
            &empty_usage,
            &now,
        ),
        UsageLimitDecision::Wait(PendingUsageLimitContinue {
            send_at: UNIX_EPOCH + Duration::from_secs(expected_5pm + USAGE_LIMIT_RESET_MARGIN_SECS),
            source: ResetTimeSource::MessageText,
        })
    );

    // Completed turn with normal prose ignores.
    assert_eq!(
        decide_usage_limit_continue(
            true,
            UsageLimitTurnInput::Completed {
                last_assistant_text: "All tests pass now.",
            },
            &empty_usage,
            &now,
        ),
        UsageLimitDecision::Ignore
    );

    // Imminent timestamp slightly in the past clamps to MIN_WAIT_SECS.
    let just_passed = now_secs - 5;
    let decision = decide_usage_limit_continue(
        true,
        UsageLimitTurnInput::Error {
            error: &format!("Claude AI usage limit reached|{just_passed}"),
            last_assistant_text: None,
        },
        &empty_usage,
        &now,
    );
    let expected_min = UNIX_EPOCH
        + Duration::from_secs(
            (just_passed + USAGE_LIMIT_RESET_MARGIN_SECS).max(now_secs + USAGE_LIMIT_MIN_WAIT_SECS),
        );
    assert_eq!(
        decision,
        UsageLimitDecision::Wait(PendingUsageLimitContinue {
            send_at: expected_min,
            source: ResetTimeSource::MessageText,
        })
    );
    assert_eq!(
        Timestamp::from_second(i64::try_from(just_passed)?)?.as_second(),
        i64::try_from(just_passed)?
    );

    Ok(())
}

#[test]
fn rejects_malformed_signed_timezone_offsets_without_overflow() -> Result<(), Box<dyn Error>> {
    // Regression tests for #380: malformed double signs and signed subfields must not overflow or
    // silently resolve to a wrong reset time.
    for bad in [
        "+-1000000:00",
        "--01:00",
        "++01:00",
        "+01:-30",
        "+01:+30",
        "-01:-30",
        "UTC+-1000000:00",
        "GMT+01:-30",
        "+1:5",
        "+01:30:00",
        "+15:00",
        "+01:60",
    ] {
        assert_eq!(
            clock::parse_timezone_token(bad),
            None,
            "should reject malformed offset: {bad}"
        );
    }

    for good in [
        "+01:30",
        "-05:00",
        "+5:30",
        "+0130",
        "+2",
        "UTC+2",
        "GMT-07:00",
    ] {
        assert!(
            clock::parse_timezone_token(good).is_some(),
            "should accept valid offset: {good}"
        );
    }

    let now = fixed_now(2026, 12, 11, 11, 0, "UTC")?;
    for bad_iso in [
        "Rate limit reached. Resets at 2026-12-11T17:30:00+-1000000:00",
        "Rate limit reached. Resets at 2026-12-11T17:30:00+01:-30",
        "Rate limit reached. Resets at 2026-12-11T17:30:00--01:00",
    ] {
        assert_eq!(
            parse_reset_time_from_text(bad_iso, &now),
            None,
            "should reject malformed ISO offset: {bad_iso}"
        );
    }

    let expected_1600_utc = unix_secs(&fixed_now(2026, 12, 11, 16, 0, "UTC")?)?;
    assert_eq!(
        parse_reset_time_from_text("Resets at 2026-12-11T17:30:00+01:30", &now),
        Some(expected_1600_utc)
    );
    Ok(())
}

#[test]
fn ignores_quoted_and_reported_limit_notices_in_completed_answers() -> Result<(), Box<dyn Error>> {
    // Regression tests for #378: discussing or quoting a limit notice in normal prose must not
    // arm auto-continue.
    let now = fixed_now(2026, 12, 11, 11, 0, "UTC")?;
    let empty_usage = UsageSnapshot::default();
    for prose in [
        "I changed the warning to say you've hit your limit. Try again in 15 minutes.",
        "\"You've hit your limit. Try again in 15 minutes.\"",
        "> You've hit your limit. Try again in 15 minutes.",
        "The user sees: You've hit your usage limit. Resets in 20 minutes.",
        "The provider reported:\n\n> ⚠ Individual quota reached. Resets in 5h31m51s.",
        "The error reads: \"⚠ Individual quota reached. Resets in 5h31m51s.\"",
        "Here is the notice: Individual quota reached. Resets in 10 minutes.",
    ] {
        assert_eq!(
            extract_usage_limit_notice(prose),
            None,
            "should ignore prose/quoted notice: {prose}"
        );
        assert_eq!(
            decide_usage_limit_continue(
                true,
                UsageLimitTurnInput::Completed {
                    last_assistant_text: prose,
                },
                &empty_usage,
                &now,
            ),
            UsageLimitDecision::Ignore,
            "should not arm auto-continue for prose: {prose}"
        );
    }

    // Genuine standalone notice after a paragraph break (LF or CRLF) still triggers.
    let crlf_notice = "Finished the refactor.\r\n\r\nYou've hit your limit · resets 5pm (UTC)";
    assert_eq!(
        extract_usage_limit_notice(crlf_notice),
        Some("You've hit your limit · resets 5pm (UTC)")
    );
    Ok(())
}

#[test]
fn recognizes_google_antigravity_individual_quota_notices() -> Result<(), Box<dyn Error>> {
    // Regression tests for #472: Google Antigravity (agy) quota notice with leading warning
    // marker and compact NhNmNs countdown.
    let now = fixed_now(2026, 12, 11, 11, 0, "UTC")?;
    let now_secs = unix_secs(&now)?;
    let empty_usage = UsageSnapshot::default();
    let agy_notice = "⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 5h31m51s.";
    let expected_duration = 5 * 3600 + 31 * 60 + 51;
    let expected_send = UNIX_EPOCH
        + Duration::from_secs(now_secs + expected_duration + USAGE_LIMIT_RESET_MARGIN_SECS);

    assert!(is_usage_limit_error(agy_notice));
    assert_eq!(extract_usage_limit_notice(agy_notice), Some(agy_notice));
    assert_eq!(
        parse_reset_time_from_text(agy_notice, &now),
        Some(now_secs + expected_duration)
    );
    assert_eq!(
        parse_reset_time_from_text("Resets in 1h0m5s.", &now),
        Some(now_secs + 3605)
    );

    // Error path arms Wait.
    assert_eq!(
        decide_usage_limit_continue(
            true,
            UsageLimitTurnInput::Error {
                error: agy_notice,
                last_assistant_text: None,
            },
            &empty_usage,
            &now,
        ),
        UsageLimitDecision::Wait(PendingUsageLimitContinue {
            send_at: expected_send,
            source: ResetTimeSource::MessageText,
        })
    );

    // Completed-turn standalone notice (and variation selector ⚠️, and after paragraph break).
    for completed in [
        agy_notice,
        "⚠️ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 5h31m51s.",
        "I finished step 1.\n\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 5h31m51s.",
    ] {
        assert_eq!(
            decide_usage_limit_continue(
                true,
                UsageLimitTurnInput::Completed {
                    last_assistant_text: completed,
                },
                &empty_usage,
                &now,
            ),
            UsageLimitDecision::Wait(PendingUsageLimitContinue {
                send_at: expected_send,
                source: ResetTimeSource::MessageText,
            }),
            "should arm Wait for: {completed}"
        );
    }

    Ok(())
}
