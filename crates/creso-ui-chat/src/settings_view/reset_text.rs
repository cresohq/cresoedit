//! What Settings → Providers says about reset credits and a redemption: pure functions.

use creso_agents::{ResetCredit, ResetCredits, ResetOutcome};
use creso_ui_agents::reset_credits::RedeemError;
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Whether the redemption reset the limit, and what to tell the user about it.
#[must_use]
pub(super) fn redeem_text(result: &Result<ResetOutcome, RedeemError>) -> (bool, String) {
    let text = match result {
        Ok(ResetOutcome::Reset) => {
            tr!("agents.reset_credits.usage_limit_reset_chats_waiting_on")
        }
        Ok(ResetOutcome::NothingToReset) => {
            tr!("agents.reset_credits.no_limit_to_reset_right_now")
        }
        Ok(ResetOutcome::NoCredit) => tr!("agents.reset_credits.this_account_has_no_reset_left"),
        Ok(ResetOutcome::AlreadyRedeemed) => {
            tr!("agents.reset_credits.this_reset_was_already_redeemed")
        }
        Ok(ResetOutcome::Unknown(outcome)) => {
            return (
                false,
                tr!(
                    "agents.reset_credits.codex_answered_check_the_accounts",
                    outcome
                ),
            );
        }
        Err(RedeemError::SignInNeeded) => {
            tr!("agents.reset_credits.sign_in_to_this_account_with")
        }
        Err(RedeemError::CliMissing) => {
            tr!("agents.reset_credits.install_the_codex_cli_to_redeem")
        }
        Err(RedeemError::Failed(err)) => {
            return (
                false,
                tr!("agents.reset_credits.could_not_redeem_the_reset_check", err),
            );
        }
    };
    (
        matches!(result, Ok(ResetOutcome::Reset)),
        String::from(text),
    )
}

/// "2 resets available · first expires Dec 24", or `None` when the account has none at `now`.
#[must_use]
pub(super) fn credits_summary(credits: &ResetCredits, now: u64, tz: &TimeZone) -> Option<String> {
    let count = credits.available(now);
    if count == 0 {
        return None;
    }
    let mut text = tr_n!("agents.reset_credits.resets_available", count);
    if let Some(date) = credits
        .next_credit(now)
        .and_then(|credit| credit.expires_at)
        .and_then(|at| format_date(at, tz))
    {
        text.push_str(" · ");
        text.push_str(&if count == 1 {
            tr!("agents.reset_credits.expires", date)
        } else {
            tr!("agents.reset_credits.first_expires", date)
        });
    }
    Some(text)
}

/// Body of the confirmation dialog: the account, the credit, and its expiry.
#[must_use]
pub(super) fn confirm_detail(account: &str, credit: Option<&ResetCredit>, tz: &TimeZone) -> String {
    let mut text = tr!(
        "agents.reset_credits.redeem_one_usage_limit_reset_for",
        account
    );
    let Some(credit) = credit else {
        return text;
    };
    let name = match (&credit.title, &credit.description) {
        (Some(title), Some(description)) => format!("{title}: {description}"),
        (Some(text), None) | (None, Some(text)) => text.clone(),
        (None, None) => String::new(),
    };
    if !name.is_empty() {
        text.push_str(
            "

",
        );
        text.push_str(&tr!("agents.reset_credits.reset_name", name));
    }
    if let Some(date) = credit.expires_at.and_then(|at| format_date(at, tz)) {
        text.push('\n');
        text.push_str(&tr!("agents.reset_credits.expires_on", date));
    }
    text
}

fn format_date(unix_secs: u64, tz: &TimeZone) -> Option<String> {
    let secs = i64::try_from(unix_secs).ok()?;
    let zoned = Timestamp::from_second(secs)
        .ok()?
        .to_zoned_datetime(tz.clone());
    Some(creso_ui_shared::dates::short_month_day_year(zoned.date()))
}

#[cfg(test)]
mod tests;
