use std::fs;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;

use super::antigravity::{extract_agy_quota_windows, parse_agy_usage_response};
use super::cache::{
    CacheDecision, CacheKey, ProbeOutcome, QuotaCache, QuotaReport, open_report_at,
};
use super::claude::{ClaudeLogin, format_plan_label, load_claude_login, parse_claude_usage};
use super::copilot::parse_copilot_quota;
use super::cursor::{parse_cursor_usage, read_cursor_token_from_file};
use super::grok::{GrokLogin, load_grok_login, parse_grok_billing};
use super::http::{jwt_email, jwt_is_lapsed};
use super::opencode::{parse_opencode_usage, read_auth_key_from_file};
use crate::{ProviderId, UsageWindow};

fn make_jwt(claims: &serde_json::Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("{header}.{payload}.sig")
}

#[test]
fn cache_reuses_recent_results_respects_rate_limit_and_resets_elapsed_windows()
-> Result<(), Box<dyn std::error::Error>> {
    let cache = QuotaCache::default();
    let key = CacheKey {
        provider: ProviderId::Claude,
        scope: String::from("default"),
    };
    let t0 = Instant::now();

    assert_eq!(cache.begin(&key, false, t0), CacheDecision::Probe);
    // Concurrent caller sees cached slot instead of double-probing.
    assert_eq!(cache.begin(&key, false, t0), CacheDecision::UseCached(None));

    let report = QuotaReport {
        windows: vec![UsageWindow {
            label: String::from("5h Window"),
            used_percent: 42.0,
            reset_at: Some(String::from("4102444800")),
        }],
        plan_label: Some(String::from("Max 5x")),
        account_label: Some(String::from("dev@example.com (Max 5x)")),
    };
    assert_eq!(
        cache.finish(&key, ProbeOutcome::Success(report.clone()), t0),
        Some(report.clone())
    );

    // Automatic refresh within 60s reuses cache.
    assert_eq!(
        cache.begin(&key, false, t0 + Duration::from_secs(30)),
        CacheDecision::UseCached(Some(report.clone()))
    );
    // Manual refresh after 3s bypasses the 60s TTL.
    assert_eq!(
        cache.begin(&key, true, t0 + Duration::from_secs(10)),
        CacheDecision::Probe
    );

    // HTTP 429 keeps last good report and blocks even forced probes during Retry-After.
    let kept = cache.finish(
        &key,
        ProbeOutcome::RateLimited {
            retry_after_secs: Some(90),
        },
        t0 + Duration::from_secs(10),
    );
    assert!(kept.is_some());
    assert!(matches!(
        cache.begin(&key, true, t0 + Duration::from_secs(40)),
        CacheDecision::UseCached(Some(_))
    ));
    assert_eq!(
        cache.begin(&key, true, t0 + Duration::from_secs(105)),
        CacheDecision::Probe
    );

    // NoPlan clears cached limits, suppresses automatic retries, but allows manual force.
    assert_eq!(
        cache.finish(&key, ProbeOutcome::NoPlan, t0 + Duration::from_secs(105)),
        None
    );
    assert_eq!(
        cache.begin(&key, false, t0 + Duration::from_secs(200)),
        CacheDecision::UseCached(None)
    );
    assert_eq!(
        cache.begin(&key, true, t0 + Duration::from_secs(200)),
        CacheDecision::Probe
    );

    // Elapsed reset timestamp resets a kept window back to 0%.
    let opened = open_report_at(&report, 4_102_445_000);
    let first = opened.windows.first().ok_or("missing window")?;
    assert_eq!(first.used_percent.to_bits(), 0.0_f32.to_bits());
    assert_eq!(first.reset_at, None);
    Ok(())
}

#[test]
fn antigravity_parses_gemini_and_touched_third_party_buckets()
-> Result<(), Box<dyn std::error::Error>> {
    let payload = json!({
        "status": "SUCCESS",
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.65,
                                "reset_time": "2026-12-15T00:47:47Z"
                            },
                            {
                                "id": "gemini-5h",
                                "window": "5h",
                                "remaining_fraction": 0.70,
                                "reset_time": "2026-12-11T12:03:36Z"
                            }
                        ]
                    },
                    {
                        "name": "Claude and GPT models",
                        "buckets": [
                            { "id": "3p-weekly", "window": "weekly", "remaining_fraction": 1.0 },
                            {
                                "id": "3p-5h",
                                "window": "5h",
                                "remaining_fraction": 0.80,
                                "reset_time": "2026-12-11T13:00:00Z"
                            }
                        ]
                    }
                ]
            }
        }
    });

    let report = parse_agy_usage_response(&payload).ok_or("expected agy report")?;
    assert_eq!(report.windows.len(), 3);
    assert_eq!(
        report.windows.first().map(|w| w.label.as_str()),
        Some("5h Window")
    );
    assert_eq!(
        report.windows.first().map(|w| w.used_percent.round()),
        Some(30.0)
    );
    assert_eq!(
        report.windows.get(1).map(|w| w.label.as_str()),
        Some("7d Limit")
    );
    assert_eq!(
        report.windows.get(1).map(|w| w.used_percent.round()),
        Some(35.0)
    );
    assert_eq!(
        report.windows.get(2).map(|w| w.label.as_str()),
        Some("Claude/GPT 5h Window")
    );
    assert_eq!(
        report.windows.get(2).map(|w| w.used_percent.round()),
        Some(20.0)
    );

    // Proto3 JSON omits zero remaining_fraction when fully exhausted; reset_time marks 100%.
    let exhausted = extract_agy_quota_windows(&json!({
        "buckets": [
            { "window": "5h", "reset_time": "2026-12-11T15:00:00Z" },
            { "window": "weekly", "disabled": true, "remaining_fraction": 0.5 }
        ]
    }))
    .ok_or("expected exhausted buckets")?;
    assert_eq!(exhausted.len(), 1);
    assert_eq!(exhausted.first().map(|w| w.used_percent), Some(100.0));

    assert!(parse_agy_usage_response(&json!({ "status": "ERROR" })).is_none());
    Ok(())
}

#[cfg(unix)]
#[test]
fn antigravity_probes_mock_cli_and_parses_output() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mock_agy = dir.path().join("agy");
    crate::test_support::write_script(
        &mock_agy,
        r#"#!/usr/bin/env python3
import json, sys
assert sys.argv[1:] == ["-p", "/usage", "--output-format", "json", "--log-file", "/dev/null"], sys.argv
print(json.dumps({
    "status": "SUCCESS",
    "command": {
        "name": "usage",
        "data": {
            "groups": [{
                "name": "Gemini Models",
                "buckets": [
                    {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.4, "reset_time": "2026-12-11T15:00:00Z"}
                ]
            }]
        }
    }
}))
"#,
    )?;

    let spec = super::QuotaProbeSpec {
        provider: ProviderId::Antigravity,
        binary: mock_agy,
        profile: None,
        extra_env: Vec::new(),
    };
    let ProbeOutcome::Success(report) = super::antigravity::probe(&spec) else {
        return Err("expected antigravity probe to succeed".into());
    };
    assert_eq!(report.windows.len(), 1);
    assert_eq!(
        report.windows.first().map(|w| w.label.as_str()),
        Some("5h Window")
    );
    assert_eq!(
        report.windows.first().map(|w| w.used_percent.round()),
        Some(60.0)
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn acp_session_emits_quota_windows_on_connect_and_manual_refresh()
-> Result<(), Box<dyn std::error::Error>> {
    use std::collections::BTreeMap;

    use crate::{AccountProfile, AgentEvent, AgentHub, ApprovalMode, SessionLaunchSpec};

    let dir = tempfile::tempdir()?;
    let mock_agy = dir.path().join("agy");
    let state_file = dir.path().join("calls.txt");
    crate::test_support::write_script(
        &mock_agy,
        &format!(
            r#"#!/usr/bin/env python3
import json, pathlib, sys
if sys.argv[1:] == ["-p", "/usage", "--output-format", "json", "--log-file", "/dev/null"]:
    state = pathlib.Path({state_path:?})
    calls = int(state.read_text()) + 1 if state.exists() else 1
    state.write_text(str(calls))
    rem = 0.75 if calls == 1 else 0.50
    print(json.dumps({{
        "status": "SUCCESS",
        "command": {{
            "name": "usage",
            "data": {{
                "groups": [{{
                    "name": "Gemini Models",
                    "buckets": [
                        {{"id": "gemini-5h", "window": "5h", "remaining_fraction": rem, "reset_time": "2099-01-01T00:00:00Z"}}
                    ]
                }}]
            }}
        }}
    }}))
    sys.exit(0)
assert sys.argv[1:] == ["acp"], sys.argv
for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    msg = json.loads(raw)
    m, rid = msg.get("method"), msg.get("id")
    if m == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"protocolVersion": 1}}}}), flush=True)
    elif m == "session/new":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"sessionId": "agy-s1"}}}}), flush=True)
"#,
            state_path = state_file.display().to_string()
        ),
    )?;

    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();
    // Unique profile config_dir isolates this test's cache key from any other test.
    let profile = AccountProfile {
        id: String::from("test-agy-quota"),
        provider: ProviderId::Antigravity,
        label: String::from("Test"),
        account_hint: None,
        config_dir: Some(dir.path().to_path_buf()),
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    };
    let local_id = hub.spawn_session(SessionLaunchSpec {
        provider: ProviderId::Antigravity,
        binary: mock_agy,
        profile: Some(profile),
        cwd: dir.path().to_path_buf(),
        resume_remote_id: None,
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: false,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: Vec::new(),
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    })?;

    let mut initial_quota = None;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && initial_quota.is_none() {
        match rx.try_recv() {
            Ok(AgentEvent::UsageUpdated {
                local_id: id,
                usage,
            }) if id == local_id && !usage.quota_windows.is_empty() => {
                initial_quota = Some(usage.quota_windows);
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(15)),
        }
    }
    let windows = initial_quota.ok_or("expected initial quota windows on connect")?;
    assert_eq!(windows.first().map(|w| w.label.as_str()), Some("5h Window"));
    assert_eq!(windows.first().map(|w| w.used_percent.round()), Some(25.0));

    hub.shutdown_all();
    Ok(())
}

#[test]
fn claude_loads_credentials_prefers_profile_multiplier_and_parses_usage()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join(".credentials.json"),
        json!({
            "claudeAiOauth": {
                "accessToken": "sk-ant-oat01-test",
                "expiresAt": 4_102_444_800_000_u64,
                "rateLimitTier": "default_claude_max_5x",
                "subscriptionType": "team"
            }
        })
        .to_string(),
    )?;
    fs::write(
        dir.path().join(".claude.json"),
        json!({
            "oauthAccount": {
                "emailAddress": "alice@example.com",
                "userRateLimitTier": "default_claude_max_20x"
            }
        })
        .to_string(),
    )?;

    let login = load_claude_login(dir.path()).ok_or("expected claude login")?;
    assert_eq!(login.access_token, "sk-ant-oat01-test");
    assert_eq!(login.plan_label.as_deref(), Some("Team 20x"));
    assert_eq!(login.email.as_deref(), Some("alice@example.com"));
    assert_eq!(
        format_plan_label("default_claude_max_5x", "max").as_deref(),
        Some("Max 5x")
    );
    assert_eq!(format_plan_label("", "pro").as_deref(), Some("Pro"));

    let report = parse_claude_usage(
        &json!({
            "five_hour": { "utilization": 18.5, "resets_at": "2026-12-11T15:00:00+00:00" },
            "seven_day": { "utilization": 64.0, "resets_at": "2026-12-16T00:00:00Z" },
            "limits": [
                {
                    "kind": "weekly_scoped",
                    "percent": 12.0,
                    "resets_at": "2026-12-16T00:00:00Z",
                    "scope": { "model": { "display_name": "Opus" } }
                }
            ]
        }),
        &login,
    )
    .ok_or("expected claude report")?;

    assert_eq!(report.windows.len(), 3);
    assert_eq!(
        report.windows.first().map(|w| w.label.as_str()),
        Some("5h Window")
    );
    assert_eq!(
        report.windows.get(1).map(|w| w.label.as_str()),
        Some("7d Limit")
    );
    assert_eq!(
        report.windows.get(2).map(|w| w.label.as_str()),
        Some("Opus 7d Limit")
    );
    assert_eq!(
        report.windows.get(2).map(UsageWindow::short_label),
        Some("Opus 7d")
    );
    assert_eq!(
        report.account_label.as_deref(),
        Some("alice@example.com (Team 20x)")
    );
    assert!(
        parse_claude_usage(
            &json!({}),
            &ClaudeLogin {
                access_token: String::from("tok"),
                expires_at_ms: 0,
                plan_label: None,
                email: None,
            }
        )
        .is_none()
    );
    Ok(())
}

#[test]
fn cursor_reads_auth_checks_jwt_and_parses_monthly_and_weekly_limits()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let auth_path = dir.path().join("auth.json");
    let token = make_jwt(&json!({ "email": "dev@cursor.test", "exp": 2_000_000_000_u64 }));
    fs::write(
        &auth_path,
        json!({ "accessToken": token, "apiKey": "key-123" }).to_string(),
    )?;

    assert_eq!(
        read_cursor_token_from_file(&auth_path, None).as_deref(),
        Some(token.as_str())
    );
    assert_eq!(
        read_cursor_token_from_file(&auth_path, Some("key-123")).as_deref(),
        Some(token.as_str())
    );
    assert_eq!(
        read_cursor_token_from_file(&auth_path, Some("wrong-key")),
        None
    );
    assert!(!jwt_is_lapsed(&token, 1_900_000_000));
    assert!(jwt_is_lapsed(&token, 2_000_000_000));
    assert_eq!(jwt_email(&token).as_deref(), Some("dev@cursor.test"));

    let report = parse_cursor_usage(
        &json!({
            "billingCycleEnd": 1_800_000_000_000_u64,
            "planUsage": {
                "totalPercentUsed": 45,
                "autoPercentUsed": 0,
                "apiPercentUsed": 22
            },
            "spendLimitUsage": {
                "individualLimit": 2000,
                "individualUsed": 500
            }
        }),
        Some(&json!({
            "planName": "Pro",
            "includedUsagePeriod": "WEEKLY",
            "includedUsageResetsAt": 1_790_000_000_000_u64
        })),
        Some("dev@cursor.test"),
    )
    .ok_or("expected cursor report")?;

    assert_eq!(report.plan_label.as_deref(), Some("Pro"));
    assert_eq!(
        report.account_label.as_deref(),
        Some("dev@cursor.test (Pro)")
    );
    assert_eq!(report.windows.len(), 3);
    assert_eq!(
        report.windows.first().map(|w| w.label.as_str()),
        Some("7d Limit")
    );
    assert_eq!(report.windows.first().map(|w| w.used_percent), Some(45.0));
    assert_eq!(
        report.windows.get(1).map(|w| w.label.as_str()),
        Some("Named 7d Limit")
    );
    assert_eq!(
        report.windows.get(2).map(|w| w.label.as_str()),
        Some("On-demand Limit")
    );
    assert_eq!(report.windows.get(2).map(|w| w.used_percent), Some(25.0));
    Ok(())
}

#[test]
fn copilot_parses_credits_remaining_percent_and_unlimited_plans()
-> Result<(), Box<dyn std::error::Error>> {
    let report = parse_copilot_quota(&json!({
        "copilot_plan": "individual_pro",
        "quota_reset_date_utc": "2027-01-01T00:00:00Z",
        "quota_snapshots": {
            "premium_interactions": {
                "unlimited": false,
                "entitlement": 1500,
                "remaining": 1125
            }
        }
    }))
    .ok_or("expected copilot report")?;
    assert_eq!(report.plan_label.as_deref(), Some("Pro+"));
    assert_eq!(report.windows.len(), 1);
    assert_eq!(
        report.windows.first().map(|w| w.label.as_str()),
        Some("Monthly Limit")
    );
    assert_eq!(report.windows.first().map(|w| w.used_percent), Some(25.0));

    let pct_only = parse_copilot_quota(&json!({
        "copilot_plan": "individual",
        "quota_snapshots": {
            "premium_interactions": {
                "entitlement": 300,
                "percent_remaining": 40.0
            }
        }
    }))
    .ok_or("expected percent_remaining report")?;
    assert_eq!(pct_only.windows.first().map(|w| w.used_percent), Some(60.0));

    let unlimited = parse_copilot_quota(&json!({
        "copilot_plan": "enterprise",
        "quota_snapshots": {
            "premium_interactions": { "unlimited": true }
        }
    }))
    .ok_or("expected unlimited report")?;
    assert_eq!(unlimited.plan_label.as_deref(), Some("Enterprise"));
    assert_eq!(unlimited.windows, []);
    Ok(())
}

#[test]
fn grok_loads_auth_and_parses_weekly_and_unified_monthly_billing()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("auth.json"),
        json!({
            "https://x.ai": {
                "key": "grok-secret",
                "expires_at": "2099-01-01T00:00:00Z",
                "email": "grok@example.com"
            }
        })
        .to_string(),
    )?;
    fs::write(
        dir.path().join("settings_cache.json"),
        json!({
            "payload": r#"{"settings":{"subscription_tier_display":"SuperGrok"}}"#
        })
        .to_string(),
    )?;

    let login = load_grok_login(dir.path()).ok_or("expected grok login")?;
    assert_eq!(login.token, "grok-secret");
    assert_eq!(login.plan_label.as_deref(), Some("SuperGrok"));
    assert_eq!(login.email.as_deref(), Some("grok@example.com"));

    let credits = json!({
        "config": {
            "isUnifiedBillingUser": true,
            "creditUsagePercent": 32.5,
            "currentPeriod": { "type": "WEEKLY", "end": "2026-12-18T00:00:00Z" }
        }
    });
    let monthly = json!({
        "config": {
            "monthlyLimit": { "val": 100.0 },
            "used": { "val": 40.0 },
            "billingPeriodEnd": "2027-01-01T00:00:00Z"
        }
    });
    let report = parse_grok_billing(&credits, Some(&monthly), &login, 1_797_000_000)
        .ok_or("expected grok report")?;
    assert_eq!(report.windows.len(), 2);
    assert_eq!(
        report.windows.first().map(|w| w.label.as_str()),
        Some("7d Limit")
    );
    assert_eq!(report.windows.first().map(|w| w.used_percent), Some(32.5));
    assert_eq!(
        report.windows.get(1).map(|w| w.label.as_str()),
        Some("Monthly Limit")
    );
    assert_eq!(report.windows.get(1).map(|w| w.used_percent), Some(40.0));
    assert_eq!(
        report.account_label.as_deref(),
        Some("grok@example.com (SuperGrok)")
    );

    // Unified user with omitted creditUsagePercent defers to monthly quota.
    let deferred = parse_grok_billing(
        &json!({
            "config": {
                "isUnifiedBillingUser": true,
                "currentPeriod": { "type": "WEEKLY", "end": "2026-12-18T00:00:00Z" }
            }
        }),
        Some(&monthly),
        &GrokLogin {
            token: String::from("t"),
            expires_at_secs: None,
            email: None,
            plan_label: None,
        },
        1_797_000_000,
    )
    .ok_or("expected deferred monthly report")?;
    assert_eq!(deferred.windows.len(), 1);
    assert_eq!(
        deferred.windows.first().map(|w| w.label.as_str()),
        Some("Monthly Limit")
    );
    Ok(())
}

#[test]
fn opencode_reads_auth_keys_and_parses_go_usage_windows() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let auth_path = dir.path().join("auth.json");
    fs::write(
        &auth_path,
        json!({
            "opencode": { "key": "$ENV_REF" },
            "opencode-go": { "key": "oc-go-key" }
        })
        .to_string(),
    )?;
    assert_eq!(
        read_auth_key_from_file(&auth_path).as_deref(),
        Some("oc-go-key")
    );

    let report = parse_opencode_usage(
        &json!({
            "usage": {
                "rolling": { "percent": 22.0, "resetInSec": 3600 },
                "weekly": { "percent": 55.0, "status": "rate-limited", "resetsAt": "2026-12-18T00:00:00Z" },
                "monthly": { "percent": 14.0, "resetsAt": "2027-01-01T00:00:00Z" }
            }
        }),
        1_700_000_000,
    )
    .ok_or("expected opencode report")?;

    assert_eq!(report.plan_label.as_deref(), Some("Go"));
    assert_eq!(report.windows.len(), 3);
    assert_eq!(
        report.windows.first().map(|w| w.label.as_str()),
        Some("5h Window")
    );
    assert_eq!(
        report.windows.first().and_then(|w| w.reset_at.as_deref()),
        Some("1700003600")
    );
    // rate-limited window pins to 100%.
    assert_eq!(report.windows.get(1).map(|w| w.used_percent), Some(100.0));
    assert_eq!(
        report.windows.get(2).map(|w| w.label.as_str()),
        Some("Monthly Limit")
    );
    Ok(())
}
