use std::path::{Path, PathBuf};

use creso_core::clock::unix_secs;
use num_traits::AsPrimitive as _;
use serde_json::Value;

use super::QuotaProbeSpec;
use super::cache::{ProbeOutcome, QuotaReport};
use super::http::{
    HttpJsonResult, env_var, jwt_email, jwt_is_lapsed, normalize_reset_value, post_json,
    read_json_file,
};
use crate::UsageWindow;

const DEFAULT_API_BASE_URL: &str = "https://api2.cursor.sh";
const DASHBOARD_SERVICE: &str = "aiserver.v1.DashboardService";

pub(super) fn probe(spec: &QuotaProbeSpec) -> ProbeOutcome {
    let Some(token) = resolve_cursor_token(spec) else {
        return ProbeOutcome::Unavailable;
    };
    if jwt_is_lapsed(&token, unix_secs()) {
        return ProbeOutcome::Unavailable;
    }

    let base_url = resolve_api_base_url(spec);
    let auth_header = format!("Bearer {token}");
    let headers = [
        ("Connect-Protocol-Version", "1"),
        ("Authorization", auth_header.as_str()),
        ("x-cursor-client-type", "cli"),
    ];

    let period_url = format!("{base_url}/{DASHBOARD_SERVICE}/GetCurrentPeriodUsage");
    let period = match post_json(&period_url, &headers, "{}") {
        HttpJsonResult::Ok(payload) => payload,
        HttpJsonResult::Status {
            code: 429,
            retry_after_secs,
        } => return ProbeOutcome::RateLimited { retry_after_secs },
        HttpJsonResult::Status { .. } | HttpJsonResult::TransportError => {
            return ProbeOutcome::Unavailable;
        }
    };

    let plan_url = format!("{base_url}/{DASHBOARD_SERVICE}/GetPlanInfo");
    let plan_info = match post_json(&plan_url, &headers, "{}") {
        HttpJsonResult::Ok(payload) => payload.get("planInfo").cloned(),
        HttpJsonResult::Status { .. } | HttpJsonResult::TransportError => None,
    };

    let email = jwt_email(&token);
    parse_cursor_usage(&period, plan_info.as_ref(), email.as_deref())
        .map_or(ProbeOutcome::Unavailable, ProbeOutcome::Success)
}

fn resolve_api_base_url(spec: &QuotaProbeSpec) -> String {
    if let Some(configured) = env_var(&spec.extra_env, "CURSOR_API_ENDPOINT") {
        let trimmed = configured.trim_end_matches('/');
        if trimmed.starts_with("https://") {
            return trimmed.to_owned();
        }
    }
    String::from(DEFAULT_API_BASE_URL)
}

pub(super) fn resolve_cursor_token(spec: &QuotaProbeSpec) -> Option<String> {
    let isolated_dir = spec
        .profile
        .as_ref()
        .and_then(|profile| profile.config_dir.as_deref());
    if isolated_dir.is_none()
        && let Some(bearer) = env_var(&spec.extra_env, "CURSOR_AUTH_TOKEN")
    {
        return Some(bearer);
    }

    let auth_path = resolve_auth_path(spec, isolated_dir)?;
    let api_key = env_var(&spec.extra_env, "CURSOR_API_KEY");
    read_cursor_token_from_file(&auth_path, api_key.as_deref())
}

fn resolve_auth_path(spec: &QuotaProbeSpec, isolated_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = isolated_dir {
        return Some(dir.join("auth.json"));
    }
    if let Some(configured) = env_var(&spec.extra_env, "CURSOR_AUTH_PATH") {
        return Some(PathBuf::from(configured));
    }
    if let Some(config_dir) = dirs::config_dir() {
        let primary = config_dir.join("cursor").join("auth.json");
        if primary.is_file() {
            return Some(primary);
        }
    }
    dirs::home_dir().map(|home| home.join(".config").join("cursor").join("auth.json"))
}

pub(super) fn read_cursor_token_from_file(path: &Path, api_key: Option<&str>) -> Option<String> {
    let auth = read_json_file(path)?;
    let traded = auth
        .get("accessToken")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tok| !tok.is_empty())?;
    if let Some(expected_key) = api_key {
        let stored_key = auth
            .get("apiKey")
            .and_then(Value::as_str)
            .map_or_default(str::trim);
        if stored_key != expected_key {
            return None;
        }
    }
    Some(traded.to_owned())
}

pub(super) fn parse_cursor_usage(
    period: &Value,
    plan_info: Option<&Value>,
    email: Option<&str>,
) -> Option<QuotaReport> {
    if !period.is_object() {
        return None;
    }
    let plan = match period.get("planUsage") {
        Some(val) if val.is_object() => Some(val),
        Some(val) if val.is_null() => None,
        Some(_) => return None,
        None => None,
    };
    let spend = match period.get("spendLimitUsage") {
        Some(val) if val.is_object() => Some(val),
        Some(val) if val.is_null() => None,
        Some(_) => return None,
        None => None,
    };

    let cycle_reset = normalize_reset_value(period.get("billingCycleEnd"));
    let weekly = is_weekly_included(plan_info);
    let (included_label, included_reset) = if weekly {
        (
            "7d Limit",
            normalize_reset_value(plan_info.and_then(|p| p.get("includedUsageResetsAt"))),
        )
    } else {
        ("Monthly Limit", cycle_reset.clone())
    };

    let mut windows = Vec::new();
    if let Some(plan_obj) = plan {
        if let Some(total) = finite_percent(plan_obj.get("totalPercentUsed")) {
            windows.push(UsageWindow {
                label: included_label.to_owned(),
                used_percent: total,
                reset_at: included_reset.clone(),
            });
        }
        let has_total = !windows.is_empty();
        for (key, prefix) in [("autoPercentUsed", "Auto"), ("apiPercentUsed", "Named")] {
            if let Some(pct) = finite_percent(plan_obj.get(key))
                && (!has_total || pct > 0.0)
            {
                let suffix = if weekly { "7d" } else { "Monthly" };
                windows.push(UsageWindow {
                    label: format!("{prefix} {suffix} Limit"),
                    used_percent: pct,
                    reset_at: included_reset.clone(),
                });
            }
        }
    }

    if let Some(spend_obj) = spend
        && let Some(limit_cents) = finite_number(spend_obj.get("individualLimit"))
        && limit_cents > 0.0
    {
        let used_cents = finite_number(spend_obj.get("individualUsed")).unwrap_or(0.0);
        if used_cents > 0.0 || windows.is_empty() {
            let pct: f32 = ((used_cents / limit_cents) * 100.0).clamp(0.0, 100.0).as_();
            windows.push(UsageWindow {
                label: String::from("On-demand Limit"),
                used_percent: pct,
                reset_at: cycle_reset,
            });
        }
    }

    let plan_label = plan_info
        .and_then(|p| p.get("planName"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned);

    let account_label = match (email, &plan_label) {
        (Some(addr), Some(plan)) => Some(format!("{addr} ({plan})")),
        (Some(addr), None) => Some(addr.to_owned()),
        (None, Some(plan)) => Some(format!("Cursor {plan}")),
        (None, None) => None,
    };

    Some(QuotaReport {
        windows,
        plan_label,
        account_label,
    })
}

fn is_weekly_included(plan_info: Option<&Value>) -> bool {
    let Some(val) = plan_info.and_then(|p| p.get("includedUsagePeriod")) else {
        return false;
    };
    if val.is_boolean() {
        return false;
    }
    if val.as_u64() == Some(2) {
        return true;
    }
    val.as_str().is_some_and(|s| {
        let upper = s.trim().to_ascii_uppercase();
        upper == "WEEKLY" || upper == "INCLUDED_USAGE_PERIOD_WEEKLY"
    })
}

fn finite_number(value: Option<&Value>) -> Option<f64> {
    let val = value?;
    if val.is_boolean() {
        return None;
    }
    let num = val
        .as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))?;
    (num.is_finite() && num >= 0.0).then_some(num)
}

fn finite_percent(value: Option<&Value>) -> Option<f32> {
    let num = finite_number(value)?;
    Some(num.clamp(0.0, 100.0).as_())
}
