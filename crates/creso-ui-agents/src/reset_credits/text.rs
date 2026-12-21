//! What Settings → Providers says about reset credits and a redemption: pure functions.

use std::fmt::Write as _;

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
            ResetNotice::ok("Usage limit reset. Chats waiting on this account continue now."),
            true,
        ),
        Ok(ResetOutcome::NothingToReset) => done(
            ResetNotice::problem("No limit to reset right now. The reset is kept for later."),
            false,
        ),
        Ok(ResetOutcome::NoCredit) => done(
            ResetNotice::problem("This account has no reset left."),
            false,
        ),
        Ok(ResetOutcome::AlreadyRedeemed) => done(
            ResetNotice::problem("This reset was already redeemed."),
            false,
        ),
        Ok(ResetOutcome::Unknown(outcome)) => done(
            ResetNotice::problem(format!(
                "Codex answered “{outcome}”. Check the account's usage to see whether the limit was reset."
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
        return String::from(
            "Sign in to this account with ChatGPT to redeem resets (Sign In Again).",
        );
    }
    if lower.contains("not installed") {
        return String::from("Install the Codex CLI to redeem resets.");
    }
    format!("Could not redeem the reset: {err}. Check your connection and try again.")
}

/// "2 resets available · first expires Dec 24", or `None` when the account has none at `now`.
#[must_use]
pub fn credits_summary(credits: &ResetCredits, now: u64, tz: &TimeZone) -> Option<String> {
    let count = credits.available(now);
    if count == 0 {
        return None;
    }
    let mut text = if count == 1 {
        String::from("1 reset available")
    } else {
        format!("{count} resets available")
    };
    if let Some(date) = credits
        .next_credit(now)
        .and_then(|credit| credit.expires_at)
        .and_then(|at| format_date(at, tz))
    {
        let lead = if count == 1 {
            "expires"
        } else {
            "first expires"
        };
        let _ = write!(text, " · {lead} {date}");
    }
    Some(text)
}

/// Body of the confirmation dialog: the account, the credit, and its expiry.
#[must_use]
pub fn confirm_detail(account: &str, credit: Option<&ResetCredit>, tz: &TimeZone) -> String {
    let mut text = format!(
        "Redeem one usage-limit reset for “{account}”? Its Codex usage limit is reset right away. \
         Only this account is affected."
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
        let _ = write!(text, "\n\nReset: {name}");
    }
    if let Some(date) = credit.expires_at.and_then(|at| format_date(at, tz)) {
        let _ = write!(text, "\nExpires: {date}");
    }
    text
}

fn format_date(unix_secs: u64, tz: &TimeZone) -> Option<String> {
    let secs = i64::try_from(unix_secs).ok()?;
    let zoned = Timestamp::from_second(secs)
        .ok()?
        .to_zoned_datetime(tz.clone());
    Some(zoned.strftime("%b %-d, %Y").to_string())
}

#[cfg(test)]
mod tests;
