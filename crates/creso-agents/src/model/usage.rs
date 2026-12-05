use std::time::{SystemTime, UNIX_EPOCH};

use num_traits::{AsPrimitive, ToPrimitive};
use serde::{Deserialize, Serialize};

/// Rolling account rate-limit or quota window (e.g. Codex 5h burst / 7d weekly quota).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageWindow {
    /// Human-readable window name (e.g. `"5h Window"`, `"7d Limit"`).
    pub label: String,
    /// Percentage of the quota already consumed (`0.0..=100.0`).
    pub used_percent: f32,
    /// Optional formatted reset time or timestamp (UNIX epoch seconds/millis or ISO-8601 UTC).
    pub reset_at: Option<String>,
}

impl UsageWindow {
    /// Returns a compact short window tag (`"5h"`, `"7d"`, etc.) for the chat footer.
    pub fn short_label(&self) -> &str {
        self.label.split_whitespace().next().unwrap_or(&self.label)
    }

    /// Reset time as Unix seconds, when the provider reported a parseable one.
    pub fn reset_epoch_secs(&self) -> Option<u64> {
        parse_reset_epoch_secs(self.reset_at.as_deref()?.trim())
    }

    /// Formats the remaining time until this quota window resets (e.g. `"2h 14m"`, `"3d 6h"`).
    pub fn format_reset_countdown(&self) -> Option<String> {
        let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        self.format_reset_countdown_from(now_secs)
    }

    /// Formats the remaining reset duration relative to `now_epoch_secs` (testable pure helper).
    pub fn format_reset_countdown_from(&self, now_epoch_secs: u64) -> Option<String> {
        let raw = self.reset_at.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        let target_secs = parse_reset_epoch_secs(raw)?;
        let remaining = target_secs.saturating_sub(now_epoch_secs);
        if remaining < 60 {
            return Some(String::from("now"));
        }
        let mins = remaining / 60;
        if mins < 60 {
            return Some(format!("{mins}m"));
        }
        let hours = mins / 60;
        let rem_mins = mins % 60;
        if hours < 24 {
            return Some(if rem_mins == 0 {
                format!("{hours}h")
            } else {
                format!("{hours}h {rem_mins}m")
            });
        }
        let days = hours / 24;
        let rem_hours = hours % 24;
        Some(if rem_hours == 0 {
            format!("{days}d")
        } else {
            format!("{days}d {rem_hours}h")
        })
    }
}

fn parse_reset_epoch_secs(raw: &str) -> Option<u64> {
    if let Some(num) = raw
        .parse::<u64>()
        .ok()
        .or_else(|| fractional_epoch_seconds(raw.parse().ok()?))
    {
        // Values larger than year 3000 in seconds are milliseconds.
        return Some(if num > 32_503_680_000 {
            num / 1000
        } else {
            num
        });
    }
    parse_iso8601_utc_secs(raw)
}

fn fractional_epoch_seconds(value: f64) -> Option<u64> {
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    // Truncate fractional seconds and preserve saturation for large numeric timestamps.
    Some(value.to_u64().unwrap_or(u64::MAX))
}

/// Parses an RFC-3339 / ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ` or with fractional seconds).
fn parse_iso8601_utc_secs(raw: &str) -> Option<u64> {
    let trimmed = raw.strip_suffix('Z').or_else(|| raw.strip_suffix('z'))?;
    let (date_part, time_full) = trimmed
        .split_once('T')
        .or_else(|| trimmed.split_once(' '))?;
    let time_part = time_full.split('.').next()?;
    let mut date_it = date_part.split('-');
    let year: i64 = date_it.next()?.parse().ok()?;
    let month: u32 = date_it.next()?.parse().ok()?;
    let day: u32 = date_it.next()?.parse().ok()?;
    let mut time_it = time_part.split(':');
    let hour: u64 = time_it.next()?.parse().ok()?;
    let minute: u64 = time_it.next()?.parse().ok()?;
    let second: u64 = time_it.next()?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let days_since_epoch = civil_days_from_unix_epoch(year, month, day)?;
    let secs = u64::try_from(days_since_epoch).ok()?;
    Some(secs * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Howard Hinnant's civil-from-days inverse algorithm (days since 1970-01-01).
fn civil_days_from_unix_epoch(year: i64, month: u32, day: u32) -> Option<i64> {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days >= 0).then_some(days)
}

/// Combined live token usage (per session) and optional account quota telemetry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageSnapshot {
    /// Cumulative input tokens consumed in this session.
    pub input_tokens: u64,
    /// Cumulative output tokens generated in this session.
    pub output_tokens: u64,
    /// Cached input tokens (prompt caching), if reported.
    pub cached_input_tokens: u64,
    /// Current active context tokens reported directly by the provider (e.g. ACP `usage_update.used`).
    #[serde(default)]
    pub context_used_tokens: Option<u64>,
    /// Maximum context window size of the active model, if reported.
    pub context_window_tokens: Option<u64>,
    /// Active subscription plan / tier label, if reported.
    pub plan_label: Option<String>,
    /// Account-level rolling quota windows (populated natively by Codex).
    pub quota_windows: Vec<UsageWindow>,
}

impl UsageSnapshot {
    /// Latest reset time among fully used quota windows: the account is limited until then.
    pub fn exhausted_until(&self) -> Option<u64> {
        self.quota_windows
            .iter()
            .filter(|window| window.used_percent >= 100.0)
            .filter_map(UsageWindow::reset_epoch_secs)
            .max()
    }

    /// Total tokens processed in the active session (input + output, falling back to reported context used).
    pub fn total_tokens(&self) -> u64 {
        let sum = self.input_tokens.saturating_add(self.output_tokens);
        if sum > 0 {
            sum
        } else {
            self.context_used_tokens.unwrap_or(0)
        }
    }

    /// Context window fill percentage (`0.0..=100.0`) when the model limit is known.
    pub fn context_fill_percent(&self) -> Option<f32> {
        let limit = self.context_window_tokens?;
        let used = self
            .context_used_tokens
            .unwrap_or_else(|| self.total_tokens());
        token_fill_percent(used, limit)
    }

    /// Formats a token count compactly (e.g. `12.4k`, `1.2M`).
    pub fn format_tokens(tokens: u64) -> String {
        if tokens >= 1_000_000 {
            format_scaled_tokens(tokens, 1_000_000.0, 'M')
        } else if tokens >= 1_000 {
            format_scaled_tokens(tokens, 1_000.0, 'k')
        } else {
            tokens.to_string()
        }
    }
}

fn token_fill_percent(used: u64, limit: u64) -> Option<f32> {
    if limit == 0 {
        return None;
    }
    let percent = (used.to_f32()? / limit.to_f32()?) * 100.0;
    Some(percent.min(100.0))
}

fn format_scaled_tokens(tokens: u64, scale: f64, suffix: char) -> String {
    // The display rounds to one decimal place.
    let count: f64 = tokens.as_();
    let scaled = count / scale;
    format!("{scaled:.1}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_until_uses_full_windows_only() {
        let window = |used: f32, reset: &str| UsageWindow {
            label: String::from("5h"),
            used_percent: used,
            reset_at: Some(reset.to_owned()),
        };
        let mut usage = UsageSnapshot {
            quota_windows: vec![window(100.0, "1700000000"), window(40.0, "1800000000")],
            ..UsageSnapshot::default()
        };
        assert_eq!(usage.exhausted_until(), Some(1_700_000_000));
        usage.quota_windows.clear();
        assert_eq!(usage.exhausted_until(), None);
    }

    #[test]
    fn formats_rate_limit_reset_countdowns_from_epoch_and_iso() {
        let win_epoch = UsageWindow {
            label: String::from("5h Window"),
            used_percent: 25.0,
            reset_at: Some(String::from("1700007200")),
        };
        assert_eq!(win_epoch.short_label(), "5h");
        assert_eq!(
            win_epoch.format_reset_countdown_from(1_700_000_000),
            Some(String::from("2h"))
        );

        let win_iso = UsageWindow {
            label: String::from("7d Limit"),
            used_percent: 40.0,
            reset_at: Some(String::from("1970-01-03T04:00:00Z")),
        };
        assert_eq!(
            win_iso.format_reset_countdown_from(0),
            Some(String::from("2d 4h"))
        );
    }

    #[test]
    fn parses_numeric_timestamps_with_fractional_values_and_saturation() {
        assert_eq!(parse_reset_epoch_secs("1700007200.75"), Some(1_700_007_200));
        assert_eq!(
            parse_reset_epoch_secs("1.700007200123e12"),
            Some(1_700_007_200)
        );
        assert_eq!(parse_reset_epoch_secs("32503680000"), Some(32_503_680_000));
        assert_eq!(parse_reset_epoch_secs("0.5"), Some(0));
        assert_eq!(parse_reset_epoch_secs("1e30"), Some(u64::MAX / 1000));
        for invalid in ["-1.5", "-0.0", "NaN", "inf", "not a timestamp"] {
            assert_eq!(parse_reset_epoch_secs(invalid), None);
        }
    }

    #[test]
    fn context_fill_prefers_active_usage_and_caps_the_percentage() {
        let mut usage = UsageSnapshot {
            input_tokens: 20,
            output_tokens: 5,
            context_window_tokens: Some(100),
            ..UsageSnapshot::default()
        };
        assert_eq!(
            usage.context_fill_percent().map(f32::to_bits),
            Some(25.0_f32.to_bits())
        );
        usage.context_used_tokens = Some(50);
        assert_eq!(
            usage.context_fill_percent().map(f32::to_bits),
            Some(50.0_f32.to_bits())
        );
        usage.context_used_tokens = Some(u64::MAX);
        assert_eq!(
            usage.context_fill_percent().map(f32::to_bits),
            Some(100.0_f32.to_bits())
        );
        usage.context_window_tokens = Some(0);
        assert_eq!(usage.context_fill_percent(), None);
    }

    #[test]
    fn formats_token_counts_at_unit_boundaries() {
        assert_eq!(UsageSnapshot::format_tokens(999), "999");
        assert_eq!(UsageSnapshot::format_tokens(1_000), "1.0k");
        assert_eq!(UsageSnapshot::format_tokens(12_449), "12.4k");
        assert_eq!(UsageSnapshot::format_tokens(1_000_000), "1.0M");
        assert_eq!(UsageSnapshot::format_tokens(u64::MAX), "18446744073709.6M");
    }
}
