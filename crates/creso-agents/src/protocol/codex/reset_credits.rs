//! One-off Codex app-server calls for one account: reading its rate limits (with the reset
//! credits) and redeeming a usage-limit reset credit.
//!
//! Each call starts `codex app-server` with the account's own profile (`CODEX_HOME`), so it only
//! ever reads or changes that account, and never starts a thread or a turn.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::rate_limits::CodexRateLimits;
use super::transport::{initialize_codex_rpc, spawn};
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AccountProfile, AgentError, ResetCredits, ResetOutcome, UsageSnapshot};

const READ_TIMEOUT: Duration = Duration::from_secs(8);
const CONSUME_TIMEOUT: Duration = Duration::from_secs(30);

/// Reads the quota windows and reset credits of `profile`'s account.
///
/// With `exclude_credit_details` the backend skips the credit list (the count is still
/// returned), which is the cheap read for checking whether a limit was lifted.
///
/// # Errors
///
/// Returns an error when the CLI cannot start or the request fails (not signed in, offline).
pub fn read_codex_rate_limits(
    binary: &Path,
    profile: &AccountProfile,
    cwd: &Path,
    exclude_credit_details: bool,
) -> Result<UsageSnapshot, AgentError> {
    let params = if exclude_credit_details {
        json!({ "excludeResetCreditDetails": true })
    } else {
        json!({})
    };
    let response = with_app_server(binary, profile, cwd, |rpc| {
        rpc.call("account/rateLimits/read", &params, READ_TIMEOUT)
    })?;
    Ok(usage_from_rate_limits(&response))
}

/// Redeems one usage-limit reset credit of `profile`'s account.
///
/// `idempotency_key` must stay the same when the same attempt is retried (after a timeout or a
/// network error), so the backend never redeems twice.
///
/// # Errors
///
/// Returns an error when the CLI cannot start or the request fails (for example "chatgpt
/// authentication required for rate limit reset credits").
pub fn redeem_codex_reset_credit(
    binary: &Path,
    profile: &AccountProfile,
    cwd: &Path,
    credit_id: Option<&str>,
    idempotency_key: &str,
) -> Result<ResetOutcome, AgentError> {
    let mut params = json!({ "idempotencyKey": idempotency_key });
    if let (Some(id), Some(map)) = (credit_id, params.as_object_mut()) {
        map.insert(String::from("creditId"), Value::String(id.to_owned()));
    }
    let response = with_app_server(binary, profile, cwd, |rpc| {
        rpc.call(
            "account/rateLimitResetCredit/consume",
            &params,
            CONSUME_TIMEOUT,
        )
    })?;
    Ok(ResetOutcome::parse(&response))
}

/// A random UUID (version 4) for `idempotencyKey`.
///
/// # Errors
///
/// Returns an error when the system has no random source.
pub fn new_idempotency_key() -> Result<String, AgentError> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|err| AgentError::Protocol(err.to_string()))?;
    Ok(format_uuid_v4(bytes))
}

fn format_uuid_v4(mut bytes: [u8; 16]) -> String {
    if let Some(version) = bytes.get_mut(6) {
        *version = (*version & 0x0f) | 0x40;
    }
    if let Some(variant) = bytes.get_mut(8) {
        *variant = (*variant & 0x3f) | 0x80;
    }
    let hex = hex::encode(bytes);
    let part = |range: std::ops::Range<usize>| hex.get(range).unwrap_or_default();
    format!(
        "{}-{}-{}-{}-{}",
        part(0..8),
        part(8..12),
        part(12..16),
        part(16..20),
        part(20..32)
    )
}

fn usage_from_rate_limits(response: &Value) -> UsageSnapshot {
    let mut limits = CodexRateLimits::default();
    limits.replace_all(response);
    UsageSnapshot {
        quota_windows: limits.windows(),
        reset_credits: ResetCredits::parse(response),
        ..UsageSnapshot::default()
    }
}

fn with_app_server(
    binary: &Path,
    profile: &AccountProfile,
    cwd: &Path,
    request: impl FnOnce(&JsonRpcProcess) -> Result<Value, AgentError>,
) -> Result<Value, AgentError> {
    let (rpc, _rx) = spawn(binary, cwd, Some(profile), &[])?;
    let result = initialize_codex_rpc(&rpc, READ_TIMEOUT).and_then(|()| request(&rpc));
    rpc.shutdown();
    result
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{format_uuid_v4, usage_from_rate_limits};

    #[test]
    fn idempotency_keys_are_version_4_uuids() {
        let key = format_uuid_v4([0xff; 16]);
        assert_eq!(key, "ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert_eq!(
            format_uuid_v4([0; 16]),
            "00000000-0000-4000-8000-000000000000"
        );
    }

    #[test]
    fn a_read_keeps_windows_and_credits() {
        let usage = usage_from_rate_limits(&json!({
            "rateLimits": {
                "limitId": "codex",
                "primary": { "usedPercent": 100.0, "windowDurationMins": 300, "resetsAt": 1_900_000_000 }
            },
            "rateLimitResetCredits": { "availableCount": 1, "credits": null }
        }));
        assert_eq!(usage.exhausted_until(), Some(1_900_000_000));
        assert_eq!(
            usage.reset_credits.map(|credits| credits.available_count),
            Some(1)
        );
    }
}
