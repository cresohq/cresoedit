use creso_agents::{ResetCredit, ResetCreditStatus, ResetCredits, ResetOutcome};
use jiff::tz::TimeZone;

use creso_ui_agents::reset_credits::RedeemError;

use super::{confirm_detail, credits_summary, redeem_text};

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
fn every_result_is_told_in_plain_words() {
    for (result, ok, text) in [
        (
            Ok(ResetOutcome::Reset),
            true,
            "Usage limit reset. Chats waiting on this account continue now.",
        ),
        (
            Ok(ResetOutcome::NothingToReset),
            false,
            "No limit to reset right now. The reset is kept for later.",
        ),
        (
            Ok(ResetOutcome::NoCredit),
            false,
            "This account has no reset left.",
        ),
        (
            Ok(ResetOutcome::AlreadyRedeemed),
            false,
            "This reset was already redeemed.",
        ),
        (
            Ok(ResetOutcome::Unknown(String::from("queued"))),
            false,
            "Codex answered “queued”. Check the account's usage to see whether the limit was reset.",
        ),
        (
            Err(RedeemError::SignInNeeded),
            false,
            "Sign in to this account with ChatGPT to redeem resets (Sign In Again).",
        ),
        (
            Err(RedeemError::CliMissing),
            false,
            "Install the Codex CLI to redeem resets.",
        ),
        (
            Err(RedeemError::Failed(String::from("timed out"))),
            false,
            "Could not redeem the reset: timed out. Check your connection and try again.",
        ),
    ] {
        assert_eq!(redeem_text(&result), (ok, String::from(text)), "{result:?}");
    }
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
