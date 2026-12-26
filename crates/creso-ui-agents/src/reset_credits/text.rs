//! What Settings → Providers says about reset credits and a redemption: pure functions.

use creso_agents::{ResetCredit, ResetCredits, ResetOutcome};
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// A message shown under an account after a redemption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetNotice {
    /// `true` for a success, `false` for anything the user should notice as a problem.
    pub ok: bool,
    /// Plain-words message.
    pub text: String,
}

impl ResetNotice {
    fn ok(text: &str) -> Self {
        Self {
            ok: true,
            text: text.to_owned(),
        }
    }

    fn problem(text: impl Into<String>) -> Self {
        Self {
            ok: false,
            text: text.into(),
        }
    }
}

/// What a finished redemption means for the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedeemResult {
    /// Message for the user.
    pub notice: ResetNotice,
    /// The limit was reset: waiting chats and Pilot runs continue now.
    pub limit_reset: bool,
    /// The attempt did not get an answer: a retry of the same credit reuses its idempotency key.
    pub keep_attempt: bool,
}

/// Why a redemption cannot start without the Codex CLI.
pub(super) const CODEX_NOT_INSTALLED: creso_i18n::Key =
    tr_key!("agents.reset_credits.codex_cli_not_installed");

/// Maps the result of `account/rateLimitResetCredit/consume` (or why it failed) to plain words.
#[must_use]
pub fn redeem_result(result: &Result<ResetOutcome, String>) -> RedeemResult {
    let done = |notice: ResetNotice, limit_reset: bool| RedeemResult {
        notice,
        limit_reset,
        keep_attempt: false,
    };
    match result {
        Ok(ResetOutcome::Reset) => done(
            ResetNotice::ok(tr!(
                "agents.reset_credits.usage_limit_reset_chats_waiting_on"
            )),
            true,
        ),
        Ok(ResetOutcome::NothingToReset) => done(
            ResetNotice::problem(tr!("agents.reset_credits.no_limit_to_reset_right_now")),
            false,
        ),
        Ok(ResetOutcome::NoCredit) => done(
            ResetNotice::problem(tr!("agents.reset_credits.this_account_has_no_reset_left")),
            false,
        ),
        Ok(ResetOutcome::AlreadyRedeemed) => done(
            ResetNotice::problem(tr!("agents.reset_credits.this_reset_was_already_redeemed")),
            false,
        ),
        Ok(ResetOutcome::Unknown(outcome)) => done(
            ResetNotice::problem(tr!(
                "agents.reset_credits.codex_answered_check_the_accounts",
                outcome
            )),
            false,
        ),
        Err(err) => RedeemResult {
            notice: ResetNotice::problem(error_text(err)),
            limit_reset: false,
            keep_attempt: true,
        },
    }
}

fn error_text(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("authentication required")
        || lower.contains("not signed in")
        || lower.contains("not logged in")
        || lower.contains("requires sign-in")
    {
        return String::from(tr!("agents.reset_credits.sign_in_to_this_account_with"));
    }
    if CODEX_NOT_INSTALLED.matches(err) || lower.contains("not installed") {
        return String::from(tr!("agents.reset_credits.install_the_codex_cli_to_redeem"));
    }
    tr!("agents.reset_credits.could_not_redeem_the_reset_check", err)
}

/// "2 resets available · first expires Dec 24", or `None` when the account has none at `now`.
#[must_use]
pub fn credits_summary(credits: &ResetCredits, now: u64, tz: &TimeZone) -> Option<String> {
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
pub fn confirm_detail(account: &str, credit: Option<&ResetCredit>, tz: &TimeZone) -> String {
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
