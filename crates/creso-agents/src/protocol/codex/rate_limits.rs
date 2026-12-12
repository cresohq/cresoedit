//! Per-limit-id Codex rate-limit buckets.
//!
//! `account/rateLimits/read` returns every bucket at once (`rateLimitsByLimitId`), but the
//! `account/rateLimits/updated` notification carries a single bucket (`rateLimits.limitId`).
//! Replacing all quota windows with one notification would drop the other buckets, e.g. an empty
//! `premium` update right after the `codex` bucket hit 100 % erased its reset time, so the
//! automatic `continue` after a usage limit never got scheduled. This type merges updates by
//! limit id and rebuilds the windows from all known buckets.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::mapping::parse_codex_rate_limits;
use crate::{UsageSnapshot, UsageWindow};

/// Limit id Codex uses for its general bucket (and the default when a snapshot has none).
const GENERAL_LIMIT_ID: &str = "codex";

/// Usage reported to the UI plus the rate-limit buckets its quota windows are built from.
#[derive(Debug, Default)]
pub(super) struct CodexUsage {
    /// Snapshot sent with `UsageUpdated` / `AccountUpdated`.
    pub(super) snapshot: UsageSnapshot,
    /// Buckets merged from `account/rateLimits/read` and `account/rateLimits/updated`.
    pub(super) rate_limits: CodexRateLimits,
}

/// Latest known Codex rate-limit snapshot per limit id.
#[derive(Debug, Default)]
pub(super) struct CodexRateLimits {
    buckets: BTreeMap<String, Value>,
}

impl CodexRateLimits {
    /// Replaces every bucket with the full `account/rateLimits/read` response.
    pub(super) fn replace_all(&mut self, response: &Value) {
        self.buckets.clear();
        self.merge(response);
    }

    /// Merges an `account/rateLimits/updated` notification, keeping buckets it does not name.
    pub(super) fn apply_update(&mut self, params: &Value) {
        self.merge(params);
    }

    /// Quota windows built from all known buckets.
    pub(super) fn windows(&self) -> Vec<UsageWindow> {
        if self.buckets.is_empty() {
            return Vec::new();
        }
        let map: Map<String, Value> = self
            .buckets
            .iter()
            .map(|(id, bucket)| (id.clone(), bucket.clone()))
            .collect();
        parse_codex_rate_limits(&json!({ "rateLimitsByLimitId": map }))
    }

    fn merge(&mut self, val: &Value) {
        if let Some(map) = val
            .get("rateLimitsByLimitId")
            .or_else(|| val.get("rate_limits_by_limit_id"))
            .and_then(Value::as_object)
            .filter(|map| map.values().any(Value::is_object))
        {
            for (id, bucket) in map.iter().filter(|(_, bucket)| bucket.is_object()) {
                self.buckets.insert(id.clone(), bucket.clone());
            }
            return;
        }
        let root = val
            .get("rateLimits")
            .or_else(|| val.get("rate_limits"))
            .unwrap_or(val);
        if !root.is_object() {
            return;
        }
        let id = root
            .get("limitId")
            .or_else(|| root.get("limit_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .unwrap_or(GENERAL_LIMIT_ID);
        self.buckets.insert(id.to_owned(), root.clone());
    }
}

#[cfg(test)]
mod tests;
