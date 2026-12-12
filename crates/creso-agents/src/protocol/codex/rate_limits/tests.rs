use serde_json::json;

use super::CodexRateLimits;
use crate::UsageSnapshot;

fn labels(limits: &CodexRateLimits) -> Vec<String> {
    limits.windows().into_iter().map(|w| w.label).collect()
}

#[test]
fn empty_bucket_update_keeps_exhausted_general_window() {
    let mut limits = CodexRateLimits::default();
    limits.apply_update(&json!({
        "rateLimits": {
            "limitId": "codex",
            "primary": { "usedPercent": 100.0, "windowDurationMins": 300, "resetsAt": 1_797_084_157 },
            "secondary": { "usedPercent": 16.0, "windowDurationMins": 10_080, "resetsAt": 1_797_670_957 }
        }
    }));
    limits.apply_update(&json!({
        "rateLimits": { "limitId": "premium", "primary": null, "secondary": null }
    }));

    let usage = UsageSnapshot {
        quota_windows: limits.windows(),
        ..UsageSnapshot::default()
    };
    assert_eq!(labels(&limits), ["5h Window", "7d Limit"]);
    assert_eq!(usage.exhausted_until(), Some(1_797_084_157));
}

#[test]
fn update_replaces_only_its_own_bucket() {
    let mut limits = CodexRateLimits::default();
    limits.replace_all(&json!({
        "rateLimitsByLimitId": {
            "codex": { "primary": { "usedPercent": 20, "windowDurationMins": 300 } },
            "gpt-5-pro": {
                "limitName": "GPT-5 Pro",
                "primary": { "usedPercent": 60, "windowDurationMins": 300 }
            }
        }
    }));
    limits.apply_update(&json!({
        "rateLimits": { "limitId": "codex", "primary": { "usedPercent": 75, "windowDurationMins": 300 } }
    }));

    let windows = limits.windows();
    assert_eq!(labels(&limits), ["5h Window", "GPT-5 Pro 5h"]);
    assert_eq!(windows.first().map(|w| w.used_percent), Some(75.0));
    assert_eq!(windows.get(1).map(|w| w.used_percent), Some(60.0));
}

#[test]
fn snapshot_without_limit_id_counts_as_general_bucket() {
    let mut limits = CodexRateLimits::default();
    limits.apply_update(&json!({
        "rate_limits": { "primary": { "used_percent": 10, "window_minutes": 300 } }
    }));
    limits.apply_update(&json!({
        "rate_limits": { "primary": { "used_percent": 30, "window_minutes": 300 } }
    }));
    let windows = limits.windows();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows.first().map(|w| w.used_percent), Some(30.0));
}

#[test]
fn full_read_drops_buckets_that_are_gone() {
    let mut limits = CodexRateLimits::default();
    limits.apply_update(&json!({
        "rateLimits": { "limitId": "old", "limitName": "Old", "primary": { "usedPercent": 50 } }
    }));
    limits.replace_all(&json!({
        "rateLimits": { "primary": { "usedPercent": 5, "windowDurationMins": 300 } }
    }));
    assert_eq!(labels(&limits), ["5h Window"]);

    limits.replace_all(&json!(null));
    assert_eq!(limits.windows(), Vec::new());
}
