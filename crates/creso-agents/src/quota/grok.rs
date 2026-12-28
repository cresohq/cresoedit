use std::path::{Path, PathBuf};

use creso_core::clock::unix_secs;
use num_traits::AsPrimitive as _;
use serde_json::Value;

use super::QuotaProbeSpec;
use super::cache::{ProbeOutcome, QuotaReport};
use super::http::{HttpJsonResult, env_var, get_json, normalize_reset_value, read_json_file};
use crate::UsageWindow;
use crate::model::parse_reset_epoch_secs;

const CREDITS_URL: &str = "https://cli-chat-proxy.grok.com/v1/billing?format=credits";
const MONTHLY_URL: &str = "https://cli-chat-proxy.grok.com/v1/billing";

#[derive(Debug, Clone)]
pub(super) struct GrokLogin {
    pub(super) token: String,
    pub(super) expires_at_secs: Option<u64>,
    pub(super) email: Option<String>,
    pub(super) plan_label: Option<String>,
}

pub(super) fn probe(spec: &QuotaProbeSpec) -> ProbeOutcome {
    let Some(home) = resolve_grok_home(spec) else {
        return ProbeOutcome::Unavailable;
    };
    let Some(login) = load_grok_login(&home) else {
        return ProbeOutcome::Unavailable;
    };
    let now_secs = unix_secs();
    if login.expires_at_secs.is_some_and(|exp| exp <= now_secs) {
        return ProbeOutcome::Unavailable;
    }

    let auth_header = format!("Bearer {}", login.token);
    let headers = [
        ("Authorization", auth_header.as_str()),
        ("Accept", "application/json"),
    ];

    let credits = match get_json(CREDITS_URL, &headers) {
        HttpJsonResult::Ok(payload) => payload,
        HttpJsonResult::Status {
            code: 429,
            retry_after_secs,
        } => return ProbeOutcome::RateLimited { retry_after_secs },
        HttpJsonResult::Status { .. } | HttpJsonResult::TransportError => {
            return ProbeOutcome::Unavailable;
        }
    };

    let unified = credits
        .get("config")
        .and_then(|cfg| cfg.get("isUnifiedBillingUser"))
        .and_then(Value::as_bool)
        == Some(true);

    let monthly_payload = if unified {
        match get_json(MONTHLY_URL, &headers) {
            HttpJsonResult::Ok(payload) => Some(payload),
            HttpJsonResult::Status { .. } | HttpJsonResult::TransportError => None,
        }
    } else {
        None
    };

    parse_grok_billing(&credits, monthly_payload.as_ref(), &login, now_secs)
        .map_or(ProbeOutcome::Unavailable, ProbeOutcome::Success)
}

fn resolve_grok_home(spec: &QuotaProbeSpec) -> Option<PathBuf> {
    if let Some(dir) = spec
        .profile
        .as_ref()
        .and_then(|profile| profile.config_dir.clone())
    {
        return Some(dir);
    }
    if let Some(configured) = env_var(&spec.extra_env, "GROK_HOME") {
        return Some(PathBuf::from(configured));
    }
    dirs::home_dir().map(|home| home.join(".grok"))
}

pub(super) fn load_grok_login(home: &Path) -> Option<GrokLogin> {
    let auth = read_json_file(&home.join("auth.json"))?;
    let entry = auth.as_object()?.values().find(|val| val.is_object())?;
    let token = entry
        .get("key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tok| !tok.is_empty())?
        .to_owned();
    let expires_at_secs = entry
        .get("expires_at")
        .and_then(Value::as_str)
        .and_then(parse_reset_epoch_secs);
    let email = entry
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|email| !email.is_empty())
        .map(ToOwned::to_owned);
    let plan_label = read_grok_plan(home);
    Some(GrokLogin {
        token,
        expires_at_secs,
        email,
        plan_label,
    })
}

fn read_grok_plan(home: &Path) -> Option<String> {
    let cached = read_json_file(&home.join("settings_cache.json"))?;
    let payload_str = cached.get("payload").and_then(Value::as_str)?;
    let parsed: Value = serde_json::from_str(payload_str).ok()?;
    parsed
        .get("settings")
        .and_then(|s| s.get("subscription_tier_display"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tier| !tier.is_empty())
        .map(ToOwned::to_owned)
}

pub(super) fn parse_grok_billing(
    credits: &Value,
    monthly: Option<&Value>,
    login: &GrokLogin,
    now_secs: u64,
) -> Option<QuotaReport> {
    let mut windows = Vec::new();
    match parse_credits_window(credits, true, now_secs) {
        CreditsWindow::Window(win) => {
            let is_weekly = win.label == "7d Limit";
            windows.push(win);
            if is_weekly
                && credits
                    .get("config")
                    .and_then(|c| c.get("isUnifiedBillingUser"))
                    .and_then(Value::as_bool)
                    == Some(true)
                && let Some(monthly_val) = monthly
                && let Some(monthly_win) = parse_monthly_window(monthly_val)
            {
                windows.push(monthly_win);
            }
        }
        CreditsWindow::DeferredToMonthly => {
            if let Some(monthly_val) = monthly {
                if let Some(monthly_win) = parse_monthly_window(monthly_val) {
                    windows.push(monthly_win);
                } else if let CreditsWindow::Window(fallback_win) =
                    parse_credits_window(credits, false, now_secs)
                {
                    windows.push(fallback_win);
                }
            }
        }
        CreditsWindow::Invalid => return None,
    }

    if windows.is_empty() {
        return None;
    }

    let account_label = match (&login.email, &login.plan_label) {
        (Some(email), Some(plan)) => Some(format!("{email} ({plan})")),
        (Some(email), None) => Some(email.clone()),
        (None, Some(plan)) => Some(format!("Grok {plan}")),
        (None, None) => None,
    };

    Some(QuotaReport {
        windows,
        plan_label: login.plan_label.clone(),
        account_label,
    })
}

enum CreditsWindow {
    Window(UsageWindow),
    DeferredToMonthly,
    Invalid,
}

fn parse_credits_window(data: &Value, unified: bool, now_secs: u64) -> CreditsWindow {
    let Some(config) = data.get("config").filter(|v| v.is_object()) else {
        return CreditsWindow::Invalid;
    };
    let Some(period) = config.get("currentPeriod").filter(|v| v.is_object()) else {
        return CreditsWindow::Invalid;
    };
    let Some(reset_at) = normalize_reset_value(period.get("end")) else {
        return CreditsWindow::Invalid;
    };
    let Some(end_secs) = parse_reset_epoch_secs(&reset_at) else {
        return CreditsWindow::Invalid;
    };

    let used_percent: f32 = if let Some(raw_used) = config.get("creditUsagePercent") {
        let Some(pct) = parse_amount(raw_used) else {
            return CreditsWindow::Invalid;
        };
        pct.clamp(0.0, 100.0).as_()
    } else if unified && config.get("isUnifiedBillingUser").and_then(Value::as_bool) == Some(true) {
        return CreditsWindow::DeferredToMonthly;
    } else if end_secs <= now_secs {
        return CreditsWindow::Invalid;
    } else {
        0.0
    };

    let period_type = period
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_uppercase();
    let label = if period_type.contains("WEEK") {
        String::from("7d Limit")
    } else {
        String::from("Monthly Limit")
    };

    CreditsWindow::Window(UsageWindow {
        label,
        used_percent,
        reset_at: Some(reset_at),
    })
}

fn parse_monthly_window(data: &Value) -> Option<UsageWindow> {
    let config = data.get("config").filter(|v| v.is_object())?;
    let quota = parse_amount(config.get("monthlyLimit")?)?;
    if quota <= 0.0 {
        return None;
    }
    let used = parse_amount(config.get("used")?)?;
    let reset_at = normalize_reset_value(config.get("billingPeriodEnd"))?;
    let _ = parse_reset_epoch_secs(&reset_at)?;
    let used_percent: f32 = ((used / quota) * 100.0).clamp(0.0, 100.0).as_();
    Some(UsageWindow {
        label: String::from("Monthly Limit"),
        used_percent,
        reset_at: Some(reset_at),
    })
}

fn parse_amount(val: &Value) -> Option<f64> {
    let zero = Value::Number(0.into());
    let inner = val
        .as_object()
        .map_or(val, |obj| obj.get("val").unwrap_or(&zero));
    if inner.is_boolean() {
        return None;
    }
    let num = inner
        .as_f64()
        .or_else(|| inner.as_str().and_then(|s| s.trim().parse::<f64>().ok()))?;
    num.is_finite().then_some(num)
}
