//! Usage limits of the agent accounts for the Companion: the limit windows shown under an open
//! chat and the account list of the Usage view (`GET /api/v1/usage`). Display data only.

use creso_agents::{ProviderId, UsageWindow};
use serde::{Deserialize, Serialize};

/// One rolling limit window of an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageLimitDto {
    /// Full name (`5h Window`).
    pub label: String,
    /// Compact name for the chat line (`5h`).
    pub short_label: String,
    /// Used share in percent.
    pub used_percent: f32,
    /// Unix seconds when the window resets, when the provider reported it.
    pub resets_at: Option<u64>,
}

impl UsageLimitDto {
    /// Maps `windows` as of `now_secs`. A window whose reset time has passed is empty again.
    #[must_use]
    pub fn from_windows(windows: &[UsageWindow], now_secs: u64) -> Vec<Self> {
        windows
            .iter()
            .map(|window| {
                let resets_at = window.reset_epoch_secs();
                let elapsed = resets_at.is_some_and(|at| at <= now_secs);
                Self {
                    label: window.label.clone(),
                    short_label: window.short_label().to_owned(),
                    used_percent: if elapsed { 0.0 } else { window.used_percent },
                    resets_at: resets_at.filter(|_| !elapsed),
                }
            })
            .collect()
    }
}

/// Why an account shows no limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageProblem {
    /// The provider reported nothing, or the read failed.
    NoData,
    /// The account is not signed in.
    NotSignedIn,
}

/// One agent account and its limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountUsageDto {
    /// Provider the account belongs to.
    pub provider: ProviderId,
    /// Provider display name (group heading).
    pub provider_label: String,
    /// Account name from Settings → Providers.
    pub account_label: String,
    /// Subscription plan, when known.
    pub plan_label: Option<String>,
    /// Last known limits.
    pub limits: Vec<UsageLimitDto>,
    /// Age of `limits` in seconds (`None` without data).
    pub age_secs: Option<u64>,
    /// A read of this account runs or waits.
    pub refreshing: bool,
    /// Why there are no limits (`None` with limits or while the first read runs).
    pub problem: Option<UsageProblem>,
}

/// Response of `GET /api/v1/usage` and `POST /api/v1/usage/refresh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountUsageResponse {
    /// Accounts in provider order.
    pub accounts: Vec<AccountUsageDto>,
}

/// Completion of an account usage request from an HTTP client.
#[derive(Debug, Clone)]
pub struct AccountUsageReply(async_channel::Sender<AccountUsageResponse>);

impl AccountUsageReply {
    pub(crate) fn new() -> (Self, async_channel::Receiver<AccountUsageResponse>) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Returns the accounts to the requesting client.
    pub fn respond(self, response: AccountUsageResponse) {
        let _ = self.0.try_send(response);
    }
}

impl PartialEq for AccountUsageReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for AccountUsageReply {}

#[cfg(test)]
mod tests {
    use creso_agents::UsageWindow;

    use super::UsageLimitDto;

    fn window(reset_at: Option<&str>) -> UsageWindow {
        UsageWindow {
            label: String::from("5h Window"),
            used_percent: 62.0,
            reset_at: reset_at.map(ToOwned::to_owned),
        }
    }

    #[test]
    fn windows_get_short_names_and_unix_resets() {
        let windows = [window(Some("2000")), window(Some("1900000000000"))];
        let limits = UsageLimitDto::from_windows(&windows, 1000);
        let resets: Vec<_> = limits.iter().map(|limit| limit.resets_at).collect();
        assert_eq!(resets, [Some(2000), Some(1_900_000_000)]);
        assert!(limits.iter().all(|limit| limit.short_label == "5h"));
    }

    #[test]
    fn an_elapsed_window_is_empty_again() {
        let limits = UsageLimitDto::from_windows(&[window(Some("2000")), window(None)], 2000);
        let shown: Vec<_> = limits
            .iter()
            .map(|limit| (limit.used_percent.round(), limit.resets_at))
            .collect();
        assert_eq!(shown, [(0.0, None), (62.0, None)]);
    }
}
