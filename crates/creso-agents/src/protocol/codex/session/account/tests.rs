//! Reading the account on a fake `codex app-server`.

use std::error::Error;
use std::path::Path;

use async_channel::Receiver;
use serde_json::json;

use super::{probe_codex_sign_in, refresh_codex_account};
use crate::AgentEvent;
use crate::protocol::codex::rate_limits::CodexUsage;
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::test_support::write_script;

/// Label, window percentages, and count of reset credits of the last reported account.
fn reported(events: &Receiver<AgentEvent>) -> Option<(Option<String>, Vec<f32>, Option<u32>)> {
    let AgentEvent::AccountUpdated {
        account_label,
        usage,
        ..
    } = events.try_recv().ok()?
    else {
        return None;
    };
    let percent = usage.quota_windows.iter().map(|w| w.used_percent).collect();
    let credits = usage.reset_credits.map(|credits| credits.available_count);
    Some((account_label, percent, credits))
}

#[test]
fn only_a_fresh_limit_read_reports_reset_credits() -> Result<(), Box<dyn Error>> {
    // Fake Codex: a good read, the account after a notification, another good read, one where only
    // the limits fail, and one where the account itself fails.
    let script = r#"account='"result":{"account":{"email":"dev@example.com","planType":"plus"}}'
answer() { IFS= read -r request || exit 1; printf '{"jsonrpc":"2.0","id":%s,%s}\n' "$1" "$2"; }
limits() { answer "$1" '"result":{"rateLimits":{"primary":{"usedPercent":'"$2"',"windowDurationMins":300}},"rateLimitResetCredits":{"availableCount":2}}'; }
answer 1 "$account"
limits 2 40
answer 3 "$account"
answer 4 "$account"
limits 5 60
answer 6 "$account"
answer 7 '"error":{"code":-32603,"message":"limits down"}'
answer 8 '"error":{"code":-32603,"message":"account down"}'
IFS= read -r rest"#;
    let dir = tempfile::tempdir()?;
    let (rpc, _incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let (event_tx, events) = async_channel::unbounded();
    let mut usage = CodexUsage::default();
    let update =
        json!({ "rateLimits": { "primary": { "usedPercent": 55, "windowDurationMins": 300 } } });

    // Passing the last read's credits on would undo a newer read of another chat.
    for (step, notification, percent, credits) in [
        ("first read", None, 40.0, Some(2)),
        ("notification", Some(&update), 55.0, None),
        ("second read", None, 60.0, Some(2)),
        ("limits fail", None, 60.0, None),
    ] {
        let label = refresh_codex_account(7, &rpc, &mut usage, notification, &event_tx);
        assert_eq!(label.as_deref(), Some("dev@example.com (plus)"), "{step}");
        assert_eq!(
            reported(&events),
            Some((label, vec![percent], credits)),
            "{step}"
        );
    }

    let account_failed = refresh_codex_account(7, &rpc, &mut usage, None, &event_tx);
    rpc.shutdown();
    assert_eq!(account_failed, None);
    assert!(events.is_empty(), "nothing is known, nothing is reported");
    Ok(())
}

#[test]
fn an_account_or_a_server_that_needs_none_counts_as_signed_in() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let cli = dir.path().join("codex");
    for (case, account, signed_in) in [
        (
            "an API key has no email or plan",
            r#"{"account":{"type":"apiKey"},"requiresOpenaiAuth":true}"#,
            true,
        ),
        (
            "another model provider needs no account",
            r#"{"account":null,"requiresOpenaiAuth":false}"#,
            true,
        ),
        (
            "signed out",
            r#"{"account":null,"requiresOpenaiAuth":true}"#,
            false,
        ),
        ("an answer that says nothing", "{}", false),
    ] {
        write_script(
            &cli,
            &format!(
                r#"#!/bin/sh
IFS= read -r init || exit 1
printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'
IFS= read -r initialized || exit 1
IFS= read -r request || exit 1
printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{account}}}'
IFS= read -r rest
"#
            ),
        )?;
        let found =
            probe_codex_sign_in(&cli, None, dir.path()).map_err(|err| format!("{case}: {err}"))?;
        assert_eq!(found, signed_in, "{case}");
    }
    Ok(())
}
