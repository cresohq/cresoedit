use std::path::{Path, PathBuf};

use creso_core::clock::unix_secs;
use num_traits::AsPrimitive as _;
use serde_json::Value;

use super::QuotaProbeSpec;
use super::cache::{ProbeOutcome, QuotaReport};
use super::http::{HttpJsonResult, env_var, get_json, normalize_reset_value, read_json_file};
use crate::UsageWindow;

const USAGE_URL: &str = "https://opencode.ai/zen/go/v1/usage";
const PROVIDERS: [&str; 2] = ["opencode-go", "opencode"];

pub(super) fn probe(spec: &QuotaProbeSpec) -> ProbeOutcome {
    let candidates = collect_api_keys(spec);
    if candidates.is_empty() {
        return ProbeOutcome::Unavailable;
    }

    let mut saw_no_plan = false;
    for key in candidates {
        let auth_header = format!("Bearer {key}");
        let headers = [
            ("Authorization", auth_header.as_str()),
            ("Accept", "application/json"),
        ];
        match get_json(USAGE_URL, &headers) {
            HttpJsonResult::Ok(payload) => {
                if let Some(report) = parse_opencode_usage(&payload, unix_secs()) {
                    return ProbeOutcome::Success(report);
                }
            }
            HttpJsonResult::Status { code: 403, .. } => {
                saw_no_plan = true;
            }
            HttpJsonResult::Status { code: 401, .. } => {}
            HttpJsonResult::Status {
                code: 429,
                retry_after_secs,
            } => return ProbeOutcome::RateLimited { retry_after_secs },
            HttpJsonResult::Status { .. } | HttpJsonResult::TransportError => {
                return ProbeOutcome::Unavailable;
            }
        }
    }

    if saw_no_plan {
        ProbeOutcome::NoPlan
    } else {
        ProbeOutcome::Unavailable
    }
}

fn collect_api_keys(spec: &QuotaProbeSpec) -> Vec<String> {
    let mut keys = Vec::new();
    let mut push_unique = |candidate: String| {
        if !candidate.is_empty() && !keys.contains(&candidate) {
            keys.push(candidate);
        }
    };

    for var in ["OPENCODE_API_KEY", "OPENCODE_GO_API_KEY"] {
        if let Some(val) = env_var(&spec.extra_env, var) {
            push_unique(val);
        }
    }

    for path in auth_file_candidates() {
        if let Some(key) = read_auth_key_from_file(&path) {
            push_unique(key);
        }
    }
    keys
}

fn auth_file_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(data) = dirs::data_dir() {
        paths.push(data.join("opencode").join("auth.json"));
    }
    if let Some(home) = dirs::home_dir() {
        let xdg = home
            .join(".local")
            .join("share")
            .join("opencode")
            .join("auth.json");
        if !paths.contains(&xdg) {
            paths.push(xdg);
        }
    }
    paths
}

pub(super) fn read_auth_key_from_file(path: &Path) -> Option<String> {
    let parsed = read_json_file(path)?;
    let obj = parsed.as_object()?;
    for provider in PROVIDERS {
        let Some(entry) = obj.get(provider) else {
            continue;
        };
        let raw = entry
            .as_str()
            .or_else(|| entry.get("key").and_then(Value::as_str));
        if let Some(key) = raw.map(str::trim)
            && !key.is_empty()
            && !key.starts_with('!')
            && !key.starts_with('$')
        {
            return Some(key.to_owned());
        }
    }
    None
}

pub(super) fn parse_opencode_usage(payload: &Value, now_secs: u64) -> Option<QuotaReport> {
    if !payload.is_object() {
        return None;
    }
    let usage = payload
        .get("usage")
        .filter(|val| val.is_object())
        .unwrap_or(payload);

    let mut windows = Vec::new();
    for (name, alt_name, label) in [
        ("rolling", "rollingUsage", "5h Window"),
        ("weekly", "weeklyUsage", "7d Limit"),
        ("monthly", "monthlyUsage", "Monthly Limit"),
    ] {
        let Some(window) = usage
            .get(name)
            .filter(|val| val.is_object())
            .or_else(|| payload.get(alt_name).filter(|val| val.is_object()))
        else {
            continue;
        };
        let Some(mut pct) =
            parse_percent(window.get("percent").or_else(|| window.get("usagePercent")))
        else {
            continue;
        };
        if window.get("status").and_then(Value::as_str) == Some("rate-limited") {
            pct = 100.0;
        }
        let reset_at = normalize_reset_value(window.get("resetsAt")).or_else(|| {
            let secs = window.get("resetInSec").and_then(Value::as_u64)?;
            (secs > 0).then(|| now_secs.saturating_add(secs).to_string())
        });
        windows.push(UsageWindow {
            label: label.to_owned(),
            used_percent: pct,
            reset_at,
        });
    }

    if windows.is_empty() {
        return None;
    }

    Some(QuotaReport {
        windows,
        plan_label: Some(String::from("Go")),
        account_label: None,
    })
}

fn parse_percent(value: Option<&Value>) -> Option<f32> {
    let val = value?;
    if val.is_boolean() {
        return None;
    }
    let num = val
        .as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))?;
    if !num.is_finite() || num < 0.0 {
        return None;
    }
    Some(num.clamp(0.0, 100.0).as_())
}
