use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_core::clock::unix_secs;
use num_traits::AsPrimitive as _;
use serde_json::Value;
use tracing::{debug, warn};

use super::QuotaProbeSpec;
use super::cache::{ProbeOutcome, QuotaReport};
use super::http::{HttpJsonResult, env_var, get_json, normalize_reset_value, read_json_file};
use crate::UsageWindow;

const USAGE_ENDPOINT: &str = "https://api.anthropic.com/api/oauth/usage";
const OAUTH_BETA_HEADER: &str = "oauth-2025-04-20";

#[derive(Debug, Clone)]
pub(super) struct ClaudeLogin {
    pub(super) access_token: String,
    pub(super) expires_at_ms: u64,
    pub(super) plan_label: Option<String>,
    pub(super) email: Option<String>,
}

pub(super) fn probe(spec: &QuotaProbeSpec) -> ProbeOutcome {
    let Some(claude_dir) = resolve_claude_dir(spec) else {
        debug!("Claude quota probe skipped: could not resolve config directory");
        return ProbeOutcome::Unavailable;
    };
    let Some(login) = load_claude_login(&claude_dir) else {
        debug!(
            claude_dir = %claude_dir.display(),
            "Claude quota probe skipped: no OAuth credentials found"
        );
        return ProbeOutcome::Unavailable;
    };
    if login.access_token.is_empty() {
        debug!(
            claude_dir = %claude_dir.display(),
            "Claude quota probe skipped: empty OAuth access token"
        );
        return ProbeOutcome::Unavailable;
    }
    let now_ms = unix_secs().saturating_mul(1000);
    if login.expires_at_ms > 0 && login.expires_at_ms <= now_ms {
        debug!(
            claude_dir = %claude_dir.display(),
            "Claude quota probe skipped: OAuth access token expired"
        );
        return ProbeOutcome::Unavailable;
    }

    let auth_header = format!("Bearer {}", login.access_token);
    let headers = [
        ("Authorization", auth_header.as_str()),
        ("anthropic-beta", OAUTH_BETA_HEADER),
        ("Accept", "application/json"),
    ];

    match get_json(USAGE_ENDPOINT, &headers) {
        HttpJsonResult::Ok(payload) => parse_claude_usage(&payload, &login).map_or_else(
            || {
                debug!("Claude quota response contained no recognizable usage windows");
                ProbeOutcome::Unavailable
            },
            ProbeOutcome::Success,
        ),
        HttpJsonResult::Status {
            code: 429,
            retry_after_secs,
        } => {
            warn!(
                ?retry_after_secs,
                "Claude quota endpoint rate-limited (HTTP 429)"
            );
            ProbeOutcome::RateLimited { retry_after_secs }
        }
        HttpJsonResult::Status { code, .. } => {
            warn!(status = code, "Claude quota endpoint returned error status");
            ProbeOutcome::Unavailable
        }
        HttpJsonResult::TransportError => {
            warn!("Claude quota endpoint transport or JSON parse error");
            ProbeOutcome::Unavailable
        }
    }
}

fn resolve_claude_dir(spec: &QuotaProbeSpec) -> Option<PathBuf> {
    if let Some(dir) = spec
        .profile
        .as_ref()
        .and_then(|profile| profile.config_dir.clone())
    {
        return Some(dir);
    }
    if let Some(configured) = env_var(&spec.extra_env, "CLAUDE_CONFIG_DIR") {
        return Some(PathBuf::from(configured));
    }
    dirs::home_dir().map(|home| home.join(".claude"))
}

pub(super) fn load_claude_login(claude_dir: &Path) -> Option<ClaudeLogin> {
    let creds = read_credentials_json(claude_dir)?;
    let oauth = creds.get("claudeAiOauth").filter(|val| val.is_object())?;
    let access_token = oauth
        .get("accessToken")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tok| !tok.is_empty())?
        .to_owned();
    let expires_at_ms = oauth.get("expiresAt").and_then(Value::as_u64).unwrap_or(0);

    let profile = read_profile_account(claude_dir);
    let profile_tier = profile.as_ref().and_then(|acct| {
        acct.get("userRateLimitTier")
            .or_else(|| acct.get("organizationRateLimitTier"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|tier| !tier.is_empty())
    });
    let cred_tier = oauth
        .get("rateLimitTier")
        .and_then(Value::as_str)
        .map_or_default(str::trim);
    let tier = profile_tier
        .filter(|tier| extract_max_multiplier(tier).is_some())
        .unwrap_or(cred_tier);
    let subscription = oauth
        .get("subscriptionType")
        .and_then(Value::as_str)
        .map_or_default(str::trim);
    let plan_label = format_plan_label(tier, subscription);
    let email = profile
        .as_ref()
        .and_then(|acct| acct.get("emailAddress"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|email| !email.is_empty())
        .map(ToOwned::to_owned);

    Some(ClaudeLogin {
        access_token,
        expires_at_ms,
        plan_label,
        email,
    })
}

fn read_credentials_json(claude_dir: &Path) -> Option<Value> {
    if let Some(file) = read_json_file(&claude_dir.join(".credentials.json")) {
        return Some(file);
    }
    #[cfg(target_os = "macos")]
    {
        read_macos_keychain_credentials(claude_dir)
    }
    #[cfg(not(target_os = "macos"))]
    None
}

#[cfg(target_os = "macos")]
fn is_default_claude_dir(claude_dir: &Path) -> bool {
    dirs::home_dir().is_some_and(|home| home.join(".claude") == claude_dir)
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn keychain_service_names(claude_dir: &Path, is_default: bool) -> Vec<String> {
    use sha2::{Digest as _, Sha256};

    const BASE_SERVICE: &str = "Claude Code-credentials";

    let mut services = Vec::new();
    if is_default {
        services.push(String::from(BASE_SERVICE));
    }

    let push_hashed = |services: &mut Vec<String>, path: &Path| {
        let raw = path.to_string_lossy();
        let trimmed = raw.trim_end_matches('/');
        let key_path = if trimmed.is_empty() { "/" } else { trimmed };
        let digest = Sha256::digest(key_path.as_bytes());
        let hex_digest = hex::encode(digest);
        if let Some(prefix) = hex_digest.get(..8) {
            let service = format!("{BASE_SERVICE}-{prefix}");
            if !services.contains(&service) {
                services.push(service);
            }
        }
    };

    push_hashed(&mut services, claude_dir);
    if let Ok(canonical) = std::fs::canonicalize(claude_dir)
        && canonical != claude_dir
    {
        push_hashed(&mut services, &canonical);
    }
    services
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn parse_keychain_secret_json(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str(trimmed) {
        return Some(val);
    }
    if !trimmed.len().is_multiple_of(2) || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = hex::decode(trimmed).ok()?;
    let trimmed_bytes = bytes
        .iter()
        .rposition(|&b| b != 0)
        .map_or(&[][..], |last| bytes.get(..=last).unwrap_or_default());
    serde_json::from_slice(trimmed_bytes).ok()
}

#[cfg(target_os = "macos")]
fn read_macos_keychain_credentials(claude_dir: &Path) -> Option<Value> {
    use std::process::Command;
    use std::time::Duration;

    let services = keychain_service_names(claude_dir, is_default_claude_dir(claude_dir));
    for service in &services {
        let mut cmd = Command::new("/usr/bin/security");
        cmd.args(["find-generic-password", "-s", service.as_str(), "-w"]);
        let Some(raw) = super::http::run_stdout_with_timeout(&mut cmd, Duration::from_secs(4))
        else {
            continue;
        };
        if let Some(parsed) = parse_keychain_secret_json(&raw) {
            return Some(parsed);
        }
        warn!(
            service = service.as_str(),
            "Claude macOS Keychain entry was not valid JSON"
        );
    }
    debug!(
        ?services,
        "No readable Claude OAuth entry found in macOS Keychain"
    );
    None
}

fn read_profile_account(claude_dir: &Path) -> Option<Value> {
    let legacy = claude_dir.join(".config.json");
    let path = if legacy.is_file() {
        legacy
    } else if dirs::home_dir().is_some_and(|home| home.join(".claude") == claude_dir) {
        dirs::home_dir()?.join(".claude.json")
    } else {
        claude_dir.join(".claude.json")
    };
    read_json_file(&path)?
        .get("oauthAccount")
        .filter(|val| val.is_object())
        .cloned()
}

pub(super) fn format_plan_label(tier: &str, subscription: &str) -> Option<String> {
    let mut chars = subscription.chars();
    let base = chars.next().map_or_else(String::new, |first| {
        format!("{}{}", first.to_uppercase(), chars.as_str())
    });
    if let Some(mult) = extract_max_multiplier(tier) {
        let prefix = if base.is_empty() {
            "Max"
        } else {
            base.as_str()
        };
        return Some(format!("{prefix} {mult}"));
    }
    (!base.is_empty()).then_some(base)
}

fn extract_max_multiplier(tier: &str) -> Option<String> {
    let lower = tier.to_ascii_lowercase();
    let idx = lower.find("max_")?;
    let rest = lower.get(idx + 4..)?;
    let x_pos = rest.find('x')?;
    let digits = rest.get(..x_pos)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(format!("{digits}x"))
}

pub(super) fn parse_claude_usage(payload: &Value, login: &ClaudeLogin) -> Option<QuotaReport> {
    if !payload.is_object() {
        return None;
    }
    let mut windows = Vec::new();
    if let Some(session) = payload.get("five_hour").filter(|v| v.is_object())
        && let Some(used_percent) = parse_percent(session.get("utilization"))
    {
        windows.push(UsageWindow {
            label: String::from("5h Window"),
            used_percent,
            reset_at: normalize_reset_value(session.get("resets_at")),
        });
    }
    if let Some(weekly) = payload.get("seven_day").filter(|v| v.is_object())
        && let Some(used_percent) = parse_percent(weekly.get("utilization"))
    {
        windows.push(UsageWindow {
            label: String::from("7d Limit"),
            used_percent,
            reset_at: normalize_reset_value(weekly.get("resets_at")),
        });
    }
    windows.extend(parse_scoped_limits(payload));
    if windows.is_empty() {
        return None;
    }

    let account_label = match (&login.email, &login.plan_label) {
        (Some(email), Some(plan)) => Some(format!("{email} ({plan})")),
        (Some(email), None) => Some(email.clone()),
        (None, Some(plan)) => Some(format!("Claude {plan}")),
        (None, None) => None,
    };

    Some(QuotaReport {
        windows,
        plan_label: login.plan_label.clone(),
        account_label,
    })
}

fn parse_scoped_limits(payload: &Value) -> Vec<UsageWindow> {
    let Some(entries) = payload.get("limits").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for entry in entries {
        let Some(model) = entry
            .get("scope")
            .and_then(|scope| scope.get("model"))
            .filter(|val| val.is_object())
        else {
            continue;
        };
        let Some(name) = model
            .get("display_name")
            .or_else(|| model.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let kind = entry
            .get("kind")
            .and_then(Value::as_str)
            .map_or_default(str::trim);
        let Some(used_percent) = parse_percent(entry.get("percent")) else {
            continue;
        };
        if !seen.insert((name.to_owned(), kind.to_owned())) {
            continue;
        }
        let lower_kind = kind.to_ascii_lowercase();
        let label = if lower_kind.contains("month") {
            format!("{name} Monthly Limit")
        } else if lower_kind.contains("week") || lower_kind.contains("day") {
            format!("{name} 7d Limit")
        } else if lower_kind.contains("hour") || lower_kind.contains("session") {
            format!("{name} 5h Window")
        } else {
            format!("{name} Limit")
        };
        out.push(UsageWindow {
            label,
            used_percent,
            reset_at: normalize_reset_value(entry.get("resets_at")),
        });
    }
    out
}

fn parse_percent(value: Option<&Value>) -> Option<f32> {
    let val = value?;
    if val.is_boolean() {
        return None;
    }
    let num = if let Some(f) = val.as_f64() {
        f
    } else {
        let s = val.as_str()?;
        s.trim().trim_end_matches('%').trim().parse::<f64>().ok()?
    };
    if !num.is_finite() || num < 0.0 {
        return None;
    }
    Some(num.clamp(0.0, 100.0).as_())
}
