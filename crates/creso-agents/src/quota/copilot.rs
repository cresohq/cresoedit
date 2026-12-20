use std::process::Command;
use std::time::Duration;

use num_traits::AsPrimitive as _;
use serde_json::Value;

use super::QuotaProbeSpec;
use super::cache::{ProbeOutcome, QuotaReport};
use super::http::{
    HttpJsonResult, env_var, get_json, normalize_reset_value, run_stdout_with_timeout,
};
use crate::UsageWindow;
use creso_core::search_path::enriched_path;

const QUOTA_URL: &str = "https://api.github.com/copilot_internal/user";
const GH_TOKEN_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn probe(spec: &QuotaProbeSpec) -> ProbeOutcome {
    let Some(token) = resolve_github_token(spec) else {
        return ProbeOutcome::Unavailable;
    };
    let auth_header = format!("Bearer {token}");
    let headers = [
        ("Authorization", auth_header.as_str()),
        ("Accept", "application/json"),
    ];

    match get_json(QUOTA_URL, &headers) {
        HttpJsonResult::Ok(payload) => {
            parse_copilot_quota(&payload).map_or(ProbeOutcome::Unavailable, ProbeOutcome::Success)
        }
        HttpJsonResult::Status {
            code: 429,
            retry_after_secs,
        } => ProbeOutcome::RateLimited { retry_after_secs },
        HttpJsonResult::Status { .. } | HttpJsonResult::TransportError => ProbeOutcome::Unavailable,
    }
}

fn resolve_github_token(spec: &QuotaProbeSpec) -> Option<String> {
    for var in ["COPILOT_QUOTA_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"] {
        if let Some(token) = env_var(&spec.extra_env, var) {
            return Some(token);
        }
    }
    let mut cmd = Command::new("gh");
    creso_core::child_env::hide_console(&mut cmd);
    cmd.args(["auth", "token", "--hostname", "github.com"]);
    let path = enriched_path();
    if !path.is_empty() {
        cmd.env("PATH", path);
    }
    for (key, value) in &spec.extra_env {
        cmd.env(key, value);
    }
    let output = run_stdout_with_timeout(&mut cmd, GH_TOKEN_TIMEOUT)?;
    let trimmed = output.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(super) fn parse_copilot_quota(payload: &Value) -> Option<QuotaReport> {
    let snapshot = payload
        .get("quota_snapshots")
        .and_then(|s| s.get("premium_interactions"))
        .filter(|val| val.is_object())?;

    let unlimited = snapshot.get("unlimited").and_then(Value::as_bool) == Some(true);
    let plan_label = payload
        .get("copilot_plan")
        .and_then(Value::as_str)
        .and_then(map_plan_label)
        .map(ToOwned::to_owned);
    let reset_at = normalize_reset_value(payload.get("quota_reset_date_utc"));

    if unlimited {
        return Some(QuotaReport {
            windows: Vec::new(),
            plan_label,
            account_label: None,
        });
    }

    let entitlement = quota_amount(snapshot.get("entitlement"))?;
    if entitlement <= 0.0 {
        return None;
    }

    let used = quota_amount(snapshot.get("credits_used")).or_else(|| {
        if let Some(remaining) = quota_amount(snapshot.get("remaining"))
            .or_else(|| quota_amount(snapshot.get("quota_remaining")))
        {
            Some((entitlement - remaining).max(0.0))
        } else {
            let pct_rem = quota_amount(snapshot.get("percent_remaining"))?;
            Some(entitlement * (100.0 - pct_rem).max(0.0) / 100.0)
        }
    })?;

    let used_percent: f32 = ((used / entitlement) * 100.0).clamp(0.0, 100.0).as_();
    let windows = vec![UsageWindow {
        label: String::from("Monthly Limit"),
        used_percent,
        reset_at,
    }];

    Some(QuotaReport {
        windows,
        plan_label,
        account_label: None,
    })
}

fn map_plan_label(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "individual" => Some("Pro"),
        "individual_pro" => Some("Pro+"),
        "business" => Some("Business"),
        "enterprise" => Some("Enterprise"),
        "free" => Some("Free"),
        "max" => Some("Max"),
        _ => None,
    }
}

fn quota_amount(value: Option<&Value>) -> Option<f64> {
    let val = value?;
    if val.is_boolean() {
        return None;
    }
    let num = val
        .as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))?;
    (num.is_finite() && num >= 0.0).then_some(num)
}
