//! Usage-limit reset credits (Codex `rateLimitResetCredits`) and the outcome of redeeming one.
//!
//! `OpenAI` sometimes grants Codex accounts free resets of their usage limit. They are reported
//! with the account's rate limits (`account/rateLimits/read`) and redeemed one at a time
//! (`account/rateLimitResetCredit/consume`).

use serde_json::Value;

use super::usage::parse_reset_epoch_secs;

/// Redemption state of one reset credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ResetCreditStatus {
    /// Can be redeemed.
    Available,
    /// A redemption is in progress.
    Redeeming,
    /// Already used.
    Redeemed,
    /// A state this version does not know.
    Unknown,
}

impl ResetCreditStatus {
    fn parse(raw: Option<&str>) -> Self {
        match raw {
            Some("available") => Self::Available,
            Some("redeeming") => Self::Redeeming,
            Some("redeemed") => Self::Redeemed,
            _ => Self::Unknown,
        }
    }
}

/// One usage-limit reset credit of an account.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResetCredit {
    /// Backend id, sent as `creditId` when redeeming.
    pub id: String,
    /// Short title (for example the reason it was granted).
    pub title: Option<String>,
    /// Longer description.
    pub description: Option<String>,
    /// Unix seconds it was granted.
    pub granted_at: Option<u64>,
    /// Unix seconds it expires (`None` = does not expire).
    pub expires_at: Option<u64>,
    /// Redemption state.
    pub status: ResetCreditStatus,
}

impl ResetCredit {
    /// `true` while it can be redeemed at `now` (Unix seconds).
    #[must_use]
    pub fn is_usable(&self, now: u64) -> bool {
        self.status == ResetCreditStatus::Available && self.expires_at.is_none_or(|at| at > now)
    }

    fn parse(value: &Value) -> Option<Self> {
        let id = string_field(value, &["id"])?;
        Some(Self {
            id,
            title: string_field(value, &["title"]),
            description: string_field(value, &["description"]),
            granted_at: time_field(value, &["grantedAt", "granted_at"]),
            expires_at: time_field(value, &["expiresAt", "expires_at"]),
            status: ResetCreditStatus::parse(
                value.get("status").and_then(Value::as_str).map(str::trim),
            ),
        })
    }
}

/// Reset credits of one account (`RateLimitResetCreditsSummary`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResetCredits {
    /// Count reported by the backend (also sent when details were skipped).
    pub available_count: u32,
    /// Details, when they were read (`None` = count only).
    pub credits: Option<Vec<ResetCredit>>,
}

impl ResetCredits {
    /// Reads `rateLimitResetCredits` from an `account/rateLimits/read` response. `None` when
    /// the response has no summary (older CLIs, API-key accounts).
    #[must_use]
    pub fn parse(response: &Value) -> Option<Self> {
        let summary = response
            .get("rateLimitResetCredits")
            .or_else(|| response.get("rate_limit_reset_credits"))
            .filter(|summary| summary.is_object())?;
        let available_count = summary
            .get("availableCount")
            .or_else(|| summary.get("available_count"))
            .and_then(Value::as_u64)
            .and_then(|count| u32::try_from(count).ok())
            .unwrap_or(0);
        let credits = summary
            .get("credits")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(ResetCredit::parse).collect());
        Some(Self {
            available_count,
            credits,
        })
    }

    /// Credits that can be redeemed at `now`, the one expiring first first (credits without
    /// expiry last).
    #[must_use]
    pub fn usable(&self, now: u64) -> Vec<&ResetCredit> {
        let mut usable: Vec<&ResetCredit> = self
            .credits
            .iter()
            .flatten()
            .filter(|credit| credit.is_usable(now))
            .collect();
        usable.sort_by_key(|credit| (credit.expires_at.is_none(), credit.expires_at));
        usable
    }

    /// How many resets can be redeemed at `now`: the usable details when known, otherwise the
    /// reported count.
    #[must_use]
    pub fn available(&self, now: u64) -> u32 {
        match &self.credits {
            Some(_) => u32::try_from(self.usable(now).len()).unwrap_or(u32::MAX),
            None => self.available_count,
        }
    }

    /// The credit a redemption uses: the usable one that expires first.
    #[must_use]
    pub fn next_credit(&self, now: u64) -> Option<&ResetCredit> {
        self.usable(now).into_iter().next()
    }
}

/// Result of `account/rateLimitResetCredit/consume`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ResetOutcome {
    /// The usage limit was reset.
    Reset,
    /// The limit is not reached: nothing was reset and the credit is kept.
    NothingToReset,
    /// The account has no credit left.
    NoCredit,
    /// The credit was redeemed already (for example by an earlier attempt).
    AlreadyRedeemed,
    /// An outcome this version does not know.
    Unknown(String),
}

impl ResetOutcome {
    /// Reads the `outcome` of a consume response.
    #[must_use]
    pub fn parse(response: &Value) -> Self {
        match response
            .get("outcome")
            .and_then(Value::as_str)
            .map(str::trim)
        {
            Some("reset") => Self::Reset,
            Some("nothingToReset" | "nothing_to_reset") => Self::NothingToReset,
            Some("noCredit" | "no_credit") => Self::NoCredit,
            Some("alreadyRedeemed" | "already_redeemed") => Self::AlreadyRedeemed,
            other => Self::Unknown(other.unwrap_or_default().to_owned()),
        }
    }
}

fn string_field(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn time_field(value: &Value, keys: &[&str]) -> Option<u64> {
    let raw = keys.iter().find_map(|key| value.get(*key))?;
    match raw {
        Value::String(text) => parse_reset_epoch_secs(text.trim()),
        Value::Number(number) => parse_reset_epoch_secs(&number.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
