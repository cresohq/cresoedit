use std::process::Command;
use std::time::Duration;

use num_traits::AsPrimitive as _;
use serde_json::Value;

use super::QuotaProbeSpec;
use super::cache::{ProbeOutcome, QuotaReport};
use super::http::{normalize_reset_value, run_stdout_with_timeout};
use crate::UsageWindow;
#[cfg(unix)]
use creso_core::search_path::enriched_path;

const AGY_USAGE_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn probe(spec: &QuotaProbeSpec) -> ProbeOutcome {
    let Some(raw) = run_agy_usage(spec) else {
        return ProbeOutcome::Unavailable;
    };
    let Ok(payload) = serde_json::from_str::<Value>(&raw) else {
        return ProbeOutcome::Unavailable;
    };
    let Some(report) = parse_agy_usage_response(&payload) else {
        return ProbeOutcome::Unavailable;
    };
    ProbeOutcome::Success(report)
}

fn run_agy_usage(spec: &QuotaProbeSpec) -> Option<String> {
    let mut cmd = Command::new(&spec.binary);
    creso_core::child_env::hide_console(&mut cmd);
    cmd.args([
        "-p",
        "/usage",
        "--output-format",
        "json",
        "--log-file",
        if cfg!(windows) { "NUL" } else { "/dev/null" },
    ]);

    // Suppress xdg-open/open so a signed-out agy binary never pops a browser window in the background.
    #[cfg(unix)]
    let _no_browser_guard = suppress_browser_opener(&mut cmd);

    for (key, value) in &spec.extra_env {
        cmd.env(key, value);
    }

    run_stdout_with_timeout(&mut cmd, AGY_USAGE_TIMEOUT)
}

#[cfg(unix)]
fn suppress_browser_opener(cmd: &mut Command) -> Option<tempfile::TempDir> {
    use std::os::unix::fs::symlink;
    use std::path::Path;

    let dir = tempfile::Builder::new()
        .prefix("creso-agy-quota-")
        .tempdir()
        .ok()?;
    let true_bin = if Path::new("/usr/bin/true").exists() {
        Path::new("/usr/bin/true")
    } else {
        Path::new("/bin/true")
    };
    let _ = symlink(true_bin, dir.path().join("xdg-open"));
    let _ = symlink(true_bin, dir.path().join("open"));

    let mut path = dir.path().as_os_str().to_os_string();
    let existing = enriched_path();
    if !existing.is_empty() {
        path.push(":");
        path.push(existing);
    }
    cmd.env("PATH", path);
    Some(dir)
}

pub(super) fn parse_agy_usage_response(payload: &Value) -> Option<QuotaReport> {
    let status = payload
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !status.is_empty() && !status.eq_ignore_ascii_case("SUCCESS") {
        return None;
    }
    let data = payload
        .get("command")
        .and_then(|cmd| cmd.get("data"))
        .filter(|val| val.is_object())?;
    let windows = extract_agy_quota_windows(data)?;
    Some(QuotaReport {
        windows,
        plan_label: None,
        account_label: None,
    })
}

pub(super) fn extract_agy_quota_windows(data: &Value) -> Option<Vec<UsageWindow>> {
    if !data.is_object() || data.get("error").is_some() {
        return None;
    }
    let raw_groups = data.get("groups");
    if raw_groups.is_some_and(|val| !val.is_array() && !val.is_null()) {
        return None;
    }
    let raw_buckets = data.get("buckets");
    if raw_buckets.is_some_and(|val| !val.is_array() && !val.is_null()) {
        return None;
    }

    let groups: Vec<&Value> = raw_groups
        .and_then(Value::as_array)
        .map_or_default(|arr| arr.iter().filter(|item| item.is_object()).collect());

    let mut windows = Vec::new();

    if groups.is_empty() {
        if let Some(buckets) = raw_buckets.and_then(Value::as_array) {
            append_primary_buckets(buckets, &mut windows);
        }
        return Some(windows);
    }

    let gemini_idx = groups.iter().position(|group| {
        group_name(group).is_some_and(|name| name.to_ascii_lowercase().contains("gemini"))
    });

    if let Some(idx) = gemini_idx
        && let Some(gemini) = groups.get(idx)
    {
        if let Some(buckets_val) = gemini.get("buckets")
            && !buckets_val.is_array()
            && !buckets_val.is_null()
        {
            return None;
        }
        if let Some(buckets) = gemini.get("buckets").and_then(Value::as_array) {
            append_primary_buckets(buckets, &mut windows);
        }
    }

    for (idx, group) in groups.iter().enumerate() {
        if Some(idx) == gemini_idx {
            continue;
        }
        let name = group_name(group).unwrap_or("3P");
        let short = if name.to_ascii_lowercase().contains("claude") {
            "Claude/GPT"
        } else {
            name
        };
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for bucket in buckets {
            let Some(used_percent) = bucket_used_percent(bucket) else {
                continue;
            };
            if used_percent <= 0.0 {
                continue;
            }
            let suffix = if is_weekly_bucket(bucket) {
                "7d Limit"
            } else {
                "5h Window"
            };
            windows.push(UsageWindow {
                label: format!("{short} {suffix}"),
                used_percent,
                reset_at: bucket_reset(bucket),
            });
        }
    }

    Some(windows)
}

fn append_primary_buckets(buckets: &[Value], out: &mut Vec<UsageWindow>) {
    let mut session: Option<&Value> = None;
    let mut weekly: Option<&Value> = None;
    for bucket in buckets {
        if bucket_used_percent(bucket).is_none() {
            continue;
        }
        if is_session_bucket(bucket) {
            session = Some(bucket);
        } else if is_weekly_bucket(bucket) {
            weekly = Some(bucket);
        }
    }
    if let Some(bucket) = session
        && let Some(used_percent) = bucket_used_percent(bucket)
    {
        out.push(UsageWindow {
            label: String::from("5h Window"),
            used_percent,
            reset_at: bucket_reset(bucket),
        });
    }
    if let Some(bucket) = weekly
        && let Some(used_percent) = bucket_used_percent(bucket)
    {
        out.push(UsageWindow {
            label: String::from("7d Limit"),
            used_percent,
            reset_at: bucket_reset(bucket),
        });
    }
}

fn group_name(group: &Value) -> Option<&str> {
    group
        .get("displayName")
        .or_else(|| group.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn bucket_field_lower(bucket: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| bucket.get(*key).and_then(Value::as_str))
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn is_session_bucket(bucket: &Value) -> bool {
    let window = bucket_field_lower(bucket, &["window"]);
    let id = bucket_field_lower(bucket, &["bucketId", "id"]);
    let name = bucket_field_lower(bucket, &["displayName", "name"]);
    window == "5h" || id.contains("5h") || name.contains("five")
}

fn is_weekly_bucket(bucket: &Value) -> bool {
    let window = bucket_field_lower(bucket, &["window"]);
    let id = bucket_field_lower(bucket, &["bucketId", "id"]);
    let name = bucket_field_lower(bucket, &["displayName", "name"]);
    window == "weekly" || id.contains("weekly") || name.contains("week")
}

fn bucket_reset(bucket: &Value) -> Option<String> {
    normalize_reset_value(bucket.get("resetTime").or_else(|| bucket.get("reset_time")))
}

fn bucket_used_percent(bucket: &Value) -> Option<f32> {
    if bucket.get("disabled").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let remaining = bucket
        .get("remainingFraction")
        .or_else(|| bucket.get("remaining_fraction"));
    let amount = bucket
        .get("remainingAmount")
        .or_else(|| bucket.get("remaining_amount"));

    if remaining.is_none()
        && let Some(amt) = amount
    {
        let is_zero = amt.as_u64() == Some(0) || amt.as_str().map(str::trim) == Some("0");
        return is_zero.then_some(100.0);
    }
    if remaining.is_none() && bucket_reset(bucket).is_some() {
        return Some(100.0);
    }
    let rem_val = remaining?;
    if rem_val.is_boolean() {
        return None;
    }
    let frac = rem_val
        .as_f64()
        .or_else(|| rem_val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))?;
    if !frac.is_finite() {
        return None;
    }
    let used = ((1.0 - frac).clamp(0.0, 1.0) * 100.0).as_();
    Some(used)
}
