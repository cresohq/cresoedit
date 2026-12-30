use num_traits::{AsPrimitive, ToPrimitive};
use serde::{Deserialize, Serialize};

use super::ResetCredits;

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
    /// Returns a compact short window tag (`"5h"`, `"7d"`, `"Opus 7d"`, etc.) for the message box.
    pub fn short_label(&self) -> &str {
        let trimmed = self.label.trim();
        let stripped = trimmed
            .strip_suffix(" Window")
            .or_else(|| trimmed.strip_suffix(" Limit"))
            .unwrap_or(trimmed)
            .trim();
        if stripped.is_empty() {
            trimmed
        } else {
            stripped
        }
    }

    /// Reset time as Unix seconds, when the provider reported a parseable one.
    pub fn reset_epoch_secs(&self) -> Option<u64> {
        parse_reset_epoch_secs(self.reset_at.as_deref()?.trim())
    }

    /// Formats the time left from `now_epoch_secs` until this quota window resets (e.g.
    /// `"2h 14m"`, `"3d 6h"`).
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

pub(crate) fn parse_reset_epoch_secs(raw: &str) -> Option<u64> {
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

/// Parses an RFC-3339 / ISO-8601 timestamp (`YYYY-MM-DDTHH:MM:SSZ`, fractional seconds,
/// or explicit `+HH:MM` / `-HH:MM` / `+HHMM` / `-HHMM` UTC offset).
fn parse_iso8601_utc_secs(raw: &str) -> Option<u64> {
    let (date_part, time_with_tz) = raw.split_once('T').or_else(|| raw.split_once(' '))?;
    let (time_and_frac, tz_offset_secs) = split_iso8601_timezone(time_with_tz)?;
    let time_part = time_and_frac.split('.').next()?;
    let mut date_it = date_part.split('-');
    let year: i64 = date_it.next()?.parse().ok()?;
    let month: u32 = date_it.next()?.parse().ok()?;
    let day: u32 = date_it.next()?.parse().ok()?;
    let mut time_it = time_part.split(':');
    let hour: i64 = time_it.next()?.parse().ok()?;
    let minute: i64 = time_it.next()?.parse().ok()?;
    let second: i64 = time_it.next()?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    let days_since_epoch = civil_days_from_unix_epoch(year, month, day)?;
    let local_secs = days_since_epoch
        .checked_mul(86_400)?
        .checked_add(hour * 3600 + minute * 60 + second)?;
    let utc_secs = local_secs.checked_sub(tz_offset_secs)?;
    u64::try_from(utc_secs).ok()
}

fn split_iso8601_timezone(time_with_tz: &str) -> Option<(&str, i64)> {
    if let Some(stripped) = time_with_tz
        .strip_suffix('Z')
        .or_else(|| time_with_tz.strip_suffix('z'))
    {
        return Some((stripped, 0));
    }
    let sign_pos = time_with_tz.rfind(['+', '-'])?;
    let (time_part, tz_part) = time_with_tz.split_at(sign_pos);
    let sign = if tz_part.starts_with('-') { -1 } else { 1 };
    let digits = tz_part.get(1..)?;
    let (hours, minutes) = if let Some((h, m)) = digits.split_once(':') {
        (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)
    } else if digits.len() == 4 {
        (
            digits.get(0..2)?.parse::<i64>().ok()?,
            digits.get(2..4)?.parse::<i64>().ok()?,
        )
    } else {
        return None;
    };
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some((time_part, sign * (hours * 3600 + minutes * 60)))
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

/// Cumulative cost reported in an ACP session usage update.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageCost {
    /// Monetary amount in the provider's currency.
    pub amount: f64,
    /// Currency code reported by the provider.
    pub currency: String,
}

/// From this use on, a quota window can be the one behind a usage-limit error.
const NEARLY_FULL_PERCENT: f32 = 90.0;

/// Combined live token usage (per session) and optional account quota telemetry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageSnapshot {
    /// Session cost, only when reported by the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<UsageCost>,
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
    /// Account-level rolling quota windows (Codex RPC, Antigravity CLI, Claude/Cursor/Copilot/Grok/OpenCode APIs).
    pub quota_windows: Vec<UsageWindow>,
    /// Usage-limit reset credits of the account (Codex), when the last full read reported them.
    /// Not saved with the chat: they change on the backend.
    #[serde(skip)]
    pub reset_credits: Option<ResetCredits>,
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

    /// Reset time after `now_secs` of the fullest quota window that is at least
    /// 90 % used. Only meaningful once the provider refused a turn because of
    /// a limit: the last report may be older than the use that filled the window.
    pub fn nearly_exhausted_until(&self, now_secs: u64) -> Option<u64> {
        self.quota_windows
            .iter()
            .filter(|window| window.used_percent >= NEARLY_FULL_PERCENT)
            .filter_map(|window| Some((window.used_percent, window.reset_epoch_secs()?)))
            .filter(|(_, reset)| *reset > now_secs)
            // Of equally full windows, the one that resets first.
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
            .map(|(_, reset)| reset)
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
mod tests;
