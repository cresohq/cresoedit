use std::error::Error;

use jiff::ZonedDateTime;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{TurnFacts, TurnVerdict, judge_turn};
use crate::FailureKind;

/// 2026-12-13 14:00 in Berlin.
fn now() -> Result<ZonedDateTime, Box<dyn Error>> {
    let tz = TimeZone::get("Europe/Berlin")?;
    Ok(Date::new(2026, 12, 13)?
        .at(14, 0, 0, 0)
        .to_zoned_datetime(tz)?)
}

fn secs(zdt: &ZonedDateTime) -> Result<u64, Box<dyn Error>> {
    Ok(u64::try_from(zdt.timestamp().as_second())?)
}

fn failed(kind: FailureKind, message: &str, limited_until: Option<u64>) -> TurnVerdict {
    TurnVerdict::Failed {
        kind,
        message: message.to_owned(),
        limited_until,
    }
}

const NOTICE: &str = "You've hit your limit · resets 5pm (Europe/Berlin)";

#[test]
fn a_normal_end_finishes() -> Result<(), Box<dyn Error>> {
    let facts = TurnFacts {
        ok: true,
        error: None,
        final_text: "Opened the PR.\n\nDone.",
        limited_until: None,
    };
    assert_eq!(judge_turn(&facts, &now()?), TurnVerdict::Finished);
    Ok(())
}

#[test]
fn claudes_limit_error_is_a_usage_limit_with_its_reset_time() -> Result<(), Box<dyn Error>> {
    let now = now()?;
    let five_pm = secs(&now)? + 3 * 3600;
    let facts = TurnFacts {
        ok: false,
        error: Some(NOTICE),
        final_text: "",
        limited_until: None,
    };
    assert_eq!(
        judge_turn(&facts, &now),
        failed(FailureKind::UsageLimit, NOTICE, Some(five_pm))
    );
    Ok(())
}

#[test]
fn a_limit_notice_as_last_reply_is_a_usage_limit() -> Result<(), Box<dyn Error>> {
    let now = now()?;
    let five_pm = secs(&now)? + 3 * 3600;
    let final_text = format!("I started on the parser.\n\n{NOTICE}");
    // Ended normally, or with a generic error: both keep the chat for the reset.
    for (ok, error) in [(true, None), (false, Some("The agent stopped."))] {
        let facts = TurnFacts {
            ok,
            error,
            final_text: &final_text,
            limited_until: None,
        };
        assert_eq!(
            judge_turn(&facts, &now),
            failed(FailureKind::UsageLimit, NOTICE, Some(five_pm))
        );
    }
    Ok(())
}

#[test]
fn telemetry_wins_and_past_resets_are_dropped() -> Result<(), Box<dyn Error>> {
    let now = now()?;
    let now_secs = secs(&now)?;
    let mut facts = TurnFacts {
        ok: false,
        error: Some("usage limit reached"),
        final_text: "",
        limited_until: Some(now_secs + 600),
    };
    let verdict = |facts: &TurnFacts<'_>| judge_turn(facts, &now);
    assert_eq!(
        verdict(&facts),
        failed(
            FailureKind::UsageLimit,
            "usage limit reached",
            Some(now_secs + 600)
        )
    );
    facts.limited_until = Some(now_secs - 600);
    assert_eq!(
        verdict(&facts),
        failed(FailureKind::UsageLimit, "usage limit reached", None)
    );
    Ok(())
}

#[test]
fn other_failures_keep_their_kind_and_no_reset() -> Result<(), Box<dyn Error>> {
    let now = now()?;
    let facts = TurnFacts {
        ok: false,
        error: Some("Please log in first"),
        final_text: NOTICE,
        limited_until: Some(secs(&now)? + 600),
    };
    assert_eq!(
        judge_turn(&facts, &now),
        failed(FailureKind::NotSignedIn, "Please log in first", None)
    );
    let crashed = TurnFacts {
        ok: false,
        error: Some("broken pipe"),
        final_text: "Working on it.",
        limited_until: None,
    };
    assert_eq!(
        judge_turn(&crashed, &now),
        failed(FailureKind::Crashed, "broken pipe", None)
    );
    Ok(())
}
