use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::QuotaProbeSpec;
use super::cache::{CacheKey, ProbeOutcome, QuotaCache, QuotaReport};
use super::claude::{keychain_service_names, parse_keychain_secret_json};
use crate::{ProviderId, UsageWindow};

fn expected_hashed_service(path: &str) -> String {
    let hex_digest = hex::encode(Sha256::digest(path.as_bytes()));
    let prefix = hex_digest.get(..8).unwrap_or_default();
    format!("Claude Code-credentials-{prefix}")
}

#[test]
fn claude_keychain_service_names_cover_default_and_custom_config_dirs() {
    let default_dir = Path::new("/nonexistent/home/.claude");
    let default_services = keychain_service_names(default_dir, true);
    assert_eq!(
        default_services,
        vec![
            String::from("Claude Code-credentials"),
            expected_hashed_service("/nonexistent/home/.claude"),
        ]
    );

    let custom_dir = Path::new("/nonexistent/profiles/claude-work");
    let custom_services = keychain_service_names(custom_dir, false);
    assert_eq!(
        custom_services,
        vec![expected_hashed_service("/nonexistent/profiles/claude-work")]
    );
    // Custom profiles must never fall back to the default Keychain item.
    assert!(
        !custom_services
            .iter()
            .any(|s| s == "Claude Code-credentials")
    );

    // Trailing slash hashes identically to the normalized path.
    let trailing = Path::new("/nonexistent/profiles/claude-work/");
    assert_eq!(keychain_service_names(trailing, false), custom_services);
}

#[test]
fn claude_keychain_secret_parses_plain_and_hex_encoded_json()
-> Result<(), Box<dyn std::error::Error>> {
    let payload = json!({
        "claudeAiOauth": {
            "accessToken": "sk-ant-oat01-secret",
            "expiresAt": 4_102_444_800_000_u64
        }
    })
    .to_string();

    let plain = parse_keychain_secret_json(&payload).ok_or("expected plain JSON")?;
    assert_eq!(
        plain
            .get("claudeAiOauth")
            .and_then(|v| v.get("accessToken"))
            .and_then(serde_json::Value::as_str),
        Some("sk-ant-oat01-secret")
    );

    // macOS `security find-generic-password -w` prints hex when the stored secret has newlines.
    let mut with_newline_and_nul = format!("{payload}\n").into_bytes();
    with_newline_and_nul.push(0);
    let hex_encoded = hex::encode(with_newline_and_nul);
    let decoded = parse_keychain_secret_json(&hex_encoded).ok_or("expected hex-decoded JSON")?;
    assert_eq!(
        decoded
            .get("claudeAiOauth")
            .and_then(|v| v.get("accessToken"))
            .and_then(serde_json::Value::as_str),
        Some("sk-ant-oat01-secret")
    );

    assert!(parse_keychain_secret_json("").is_none());
    assert!(parse_keychain_secret_json("not-json-or-hex").is_none());
    assert!(parse_keychain_secret_json("abc").is_none());
    assert!(parse_keychain_secret_json(&hex::encode("not json")).is_none());
    Ok(())
}

#[test]
fn cache_peek_returns_last_good_during_backoff_and_resets_elapsed_windows()
-> Result<(), Box<dyn std::error::Error>> {
    let cache = QuotaCache::default();
    let key = CacheKey {
        provider: ProviderId::Claude,
        scope: String::from("peek-test"),
    };
    let t0 = Instant::now();
    assert!(cache.peek(&key).is_none());

    let report = QuotaReport {
        windows: vec![
            UsageWindow {
                label: String::from("5h Window"),
                used_percent: 76.0,
                // Already in the past -> `peek` must reset it to 0%.
                reset_at: Some(String::from("1000")),
            },
            UsageWindow {
                label: String::from("7d Limit"),
                used_percent: 12.0,
                reset_at: Some(String::from("4102444800")),
            },
        ],
        plan_label: Some(String::from("Pro")),
        account_label: Some(String::from("dev@example.com (Pro)")),
    };
    let _ = cache.finish(&key, ProbeOutcome::Success(report), t0);
    let _ = cache.finish(
        &key,
        ProbeOutcome::RateLimited {
            retry_after_secs: Some(120),
        },
        t0 + Duration::from_secs(5),
    );

    let peeked = cache.peek(&key).ok_or("expected cached report")?;
    assert_eq!(peeked.plan_label.as_deref(), Some("Pro"));
    assert_eq!(
        peeked.windows.first().map(|w| w.used_percent.to_bits()),
        Some(0.0_f32.to_bits())
    );
    assert_eq!(
        peeked.windows.first().and_then(|w| w.reset_at.as_deref()),
        None
    );
    assert_eq!(peeked.windows.get(1).map(|w| w.used_percent), Some(12.0));
    Ok(())
}

#[cfg(unix)]
#[test]
fn detached_probe_emits_quota_for_parked_session_and_populates_cache()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{AccountProfile, AgentEvent, AgentHub, QuotaProbeSpec, UsageSnapshot};

    let dir = tempfile::tempdir()?;
    let mock_agy = dir.path().join("agy");
    crate::test_support::write_script(
        &mock_agy,
        r#"#!/usr/bin/env python3
import json, sys
assert sys.argv[1:] == ["-p", "/usage", "--output-format", "json", "--log-file", "/dev/null"]
print(json.dumps({
    "status": "SUCCESS",
    "command": {
        "name": "usage",
        "data": {
            "groups": [{
                "name": "Gemini Models",
                "buckets": [
                    {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.40, "reset_time": "2099-01-01T00:00:00Z"}
                ]
            }]
        }
    }
}))
"#,
    )?;

    let hub = AgentHub::new();
    let rx = hub.event_receiver();
    let profile = AccountProfile {
        id: String::from("test-detached-quota"),
        provider: ProviderId::Antigravity,
        label: String::from("Test"),
        account_hint: None,
        config_dir: Some(dir.path().to_path_buf()),
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    };
    let parked_id = 42_424;
    let base_usage = UsageSnapshot {
        input_tokens: 1_200,
        output_tokens: 340,
        ..UsageSnapshot::default()
    };
    hub.probe_quota_async(
        parked_id,
        QuotaProbeSpec {
            provider: ProviderId::Antigravity,
            binary: mock_agy,
            profile: Some(profile.clone()),
            extra_env: Vec::new(),
        },
        base_usage,
        true,
    );

    let mut received = None;
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline && received.is_none() {
        match rx.try_recv() {
            Ok(AgentEvent::UsageUpdated { local_id, usage }) if local_id == parked_id => {
                received = Some(usage);
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(15)),
        }
    }
    let usage = received.ok_or("expected detached UsageUpdated event")?;
    assert_eq!(usage.input_tokens, 1_200);
    assert_eq!(usage.output_tokens, 340);
    assert_eq!(
        usage.quota_windows.first().map(|w| w.label.as_str()),
        Some("5h Window")
    );
    assert_eq!(
        usage.quota_windows.first().map(|w| w.used_percent.round()),
        Some(60.0)
    );

    // Subsequent new/restored sessions pick up the cached quota immediately with zero I/O.
    let mut fresh_usage = UsageSnapshot::default();
    let _ = AgentHub::apply_cached_quota(ProviderId::Antigravity, Some(&profile), &mut fresh_usage);
    assert_eq!(fresh_usage.quota_windows.len(), 1);
    assert_eq!(
        fresh_usage
            .quota_windows
            .first()
            .map(|w| w.used_percent.round()),
        Some(60.0)
    );
    Ok(())
}

#[test]
fn the_sign_in_folder_is_the_profiles_the_variables_or_the_default() {
    const VAR: &str = "CRESO_TEST_SIGN_IN_DIR";
    let mut spec = QuotaProbeSpec::from_launch(&crate::test_fixtures::launch_spec(
        ProviderId::Claude,
        "claude",
        "/tmp",
    ));
    let default = dirs::home_dir().map(|home| home.join(".claude"));
    assert_eq!(spec.config_dir(VAR, ".claude"), default);
    spec.extra_env = vec![(String::from(VAR), String::from("  "))];
    assert_eq!(spec.config_dir(VAR, ".claude"), default, "a blank variable");
    spec.extra_env = vec![(String::from(VAR), String::from("/from/env"))];
    assert_eq!(
        spec.config_dir(VAR, ".claude").as_deref(),
        Some(Path::new("/from/env"))
    );
    // Another account's folder would show that account's limits.
    let mut config = crate::AgentProfilesConfig::default();
    if let Some(profile) = config.profiles.first_mut() {
        profile.config_dir = Some("/from/profile".into());
    }
    spec.profile = config.profiles.first().cloned();
    assert_eq!(
        spec.config_dir(VAR, ".claude").as_deref(),
        Some(Path::new("/from/profile"))
    );
}
