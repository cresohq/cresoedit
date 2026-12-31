//! The `OpenAI` account of a Codex session: its label, usage limits, and sign-in checks.

use std::path::Path;
use std::time::Duration;

use async_channel::Sender;
use serde_json::{Value, json};
use tracing::warn;

use crate::protocol::codex::mapping::parse_codex_account;
use crate::protocol::codex::rate_limits::CodexUsage;
use crate::protocol::codex::transport::{initialize_codex_rpc, spawn};
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AccountProfile, AgentError, AgentEvent, LocalSessionId, UsageSnapshot};

/// Time for Codex to start and to answer a question about the account. Tests start a script for it,
/// which takes long on a busy computer.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 6 });

pub(super) fn refresh_codex_account(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    usage: &mut CodexUsage,
    quota_notification: Option<&Value>,
    event_tx: &Sender<AgentEvent>,
) -> Option<String> {
    let account = rpc
        .call("account/read", &json!({}), REQUEST_TIMEOUT)
        .inspect_err(|err| warn!(local_id, %err, "Codex did not name its account"))
        .ok()?;
    let account_label = parse_codex_account(&account, &mut usage.snapshot);
    if let Some(update) = quota_notification {
        // A notification names one bucket: merge it so other buckets keep their windows. It
        // has no reset credits; resending the last read's would undo a newer read elsewhere.
        usage.rate_limits.apply_update(update);
        usage.snapshot.reset_credits = None;
    } else {
        // Reset credits mark a fresh read: a failed one must not pass on the last read's.
        let limits = rpc.call("account/rateLimits/read", &json!({}), REQUEST_TIMEOUT);
        match limits {
            Ok(limits) => {
                usage.rate_limits.replace_all(&limits);
                usage.snapshot.reset_credits = crate::ResetCredits::parse(&limits);
            }
            Err(err) => {
                warn!(local_id, %err, "Codex did not report its usage limits");
                usage.snapshot.reset_credits = None;
            }
        }
    }
    usage.snapshot.quota_windows = usage.rate_limits.windows();
    let _ = event_tx.send_blocking(AgentEvent::AccountUpdated {
        local_id,
        account_label: account_label.clone(),
        usage: usage.snapshot.clone(),
    });
    account_label
}

pub(crate) fn probe_codex_account_once(
    binary: &Path,
    profile: &AccountProfile,
    cwd: &Path,
) -> Result<Option<String>, AgentError> {
    let account = read_account(binary, Some(profile), cwd)?;
    Ok(parse_codex_account(&account, &mut UsageSnapshot::default()))
}

/// CLI API-key accounts may have no email or plan label. Check the actual account
/// instead of using the human-readable label as a proxy for authentication.
pub(crate) fn probe_codex_sign_in(
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<bool, AgentError> {
    let reply = read_account(binary, profile, cwd)?;
    Ok(reply.get("account").is_some_and(Value::is_object)
        || reply.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(false))
}

fn read_account(
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<Value, AgentError> {
    let (rpc, _rx) = spawn(binary, cwd, profile, &[])?;
    let account = initialize_codex_rpc(&rpc, REQUEST_TIMEOUT)
        .and_then(|()| rpc.call("account/read", &json!({}), REQUEST_TIMEOUT));
    rpc.shutdown();
    account
}

// These tests run a fake Codex as a /bin/sh script.
#[cfg(all(test, unix))]
mod tests;
