use creso_agents::{ResetCredit, ResetCreditStatus, ResetCredits, ResetOutcome};
use jiff::tz::TimeZone;

use super::{CODEX_NOT_INSTALLED, confirm_detail, credits_summary, redeem_result};

const NOW: u64 = 1_800_000_000;
// 2027-01-16 08:00:00 UTC
const EXPIRY: u64 = 1_800_000_000 + 86_400;

fn credit(id: &str, expires_at: Option<u64>) -> ResetCredit {
    ResetCredit {
        id: id.to_owned(),
        title: Some(String::from("Referral bonus")),
        description: Some(String::from("Thanks for inviting a friend")),
        granted_at: None,
        expires_at,
        status: ResetCreditStatus::Available,
    }
}

#[test]
fn every_outcome_is_told_in_plain_words() {
    let reset = redeem_result(&Ok(ResetOutcome::Reset));
    assert!(reset.notice.ok && reset.limit_reset && !reset.keep_attempt);

    let nothing = redeem_result(&Ok(ResetOutcome::NothingToReset));
    assert!(!nothing.notice.ok && !nothing.limit_reset && !nothing.keep_attempt);
    assert!(
        nothing
            .notice
            .text
            .starts_with("No limit to reset right now")
    );
    assert!(nothing.notice.text.contains("kept"));

    let none = redeem_result(&Ok(ResetOutcome::NoCredit));
    assert_eq!(none.notice.text, "This account has no reset left.");
    let again = redeem_result(&Ok(ResetOutcome::AlreadyRedeemed));
    assert_eq!(again.notice.text, "This reset was already redeemed.");
    let odd = redeem_result(&Ok(ResetOutcome::Unknown(String::from("queued"))));
    assert!(odd.notice.text.contains("“queued”") && !odd.limit_reset);
}

#[test]
fn errors_keep_the_attempt_for_a_retry() {
    let auth = redeem_result(&Err(String::from(
        "protocol error: chatgpt authentication required for rate limit reset credits",
    )));
    assert!(!auth.notice.ok && auth.keep_attempt && !auth.limit_reset);
    assert!(auth.notice.text.starts_with("Sign in to this account"));

    let offline = redeem_result(&Err(String::from("timed out waiting for consume")));
    assert!(offline.keep_attempt);
    assert_eq!(
        offline.notice.text,
        "Could not redeem the reset: timed out waiting for consume. Check your connection and try again."
    );

    let no_cli = redeem_result(&Err(CODEX_NOT_INSTALLED.text().to_owned()));
    assert_eq!(
        no_cli.notice.text,
        "Install the Codex CLI to redeem resets."
    );
}

#[test]
fn summary_shows_count_and_first_expiry_only_with_credits() {
    let utc = TimeZone::UTC;
    let two = ResetCredits {
        available_count: 2,
        credits: Some(vec![credit("b", None), credit("a", Some(EXPIRY))]),
    };
    assert_eq!(
        credits_summary(&two, NOW, &utc).as_deref(),
        Some("2 resets available · first expires Jan 16, 2027")
    );
    let one = ResetCredits {
        available_count: 1,
        credits: None,
    };
    assert_eq!(
        credits_summary(&one, NOW, &utc).as_deref(),
        Some("1 reset available")
    );
    let expired = ResetCredits {
        available_count: 1,
        credits: Some(vec![credit("x", Some(NOW))]),
    };
    assert_eq!(credits_summary(&expired, NOW, &utc), None);
    assert_eq!(credits_summary(&ResetCredits::default(), NOW, &utc), None);
}

#[test]
fn confirmation_names_account_credit_and_expiry() {
    let utc = TimeZone::UTC;
    let detail = confirm_detail("Work", Some(&credit("a", Some(EXPIRY))), &utc);
    assert!(detail.starts_with("Redeem one usage-limit reset for “Work”?"));
    assert!(detail.contains("Reset: Referral bonus: Thanks for inviting a friend"));
    assert!(detail.ends_with("Expires: Jan 16, 2027"));
    let plain = confirm_detail("Personal", None, &utc);
    assert!(!plain.contains("Reset:") && !plain.contains("Expires:"));
}
