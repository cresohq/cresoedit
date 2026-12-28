//! Cue scanning, ISO-8601/epoch extraction, and relative-duration parsing for quota reset text.

use creso_core::text::strip_prefix_ignore_ascii_case;
use jiff::ZonedDateTime;
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;

use super::clock::{is_dotted_date_prefix, parse_absolute_clause, parse_timezone_token};
use super::{USAGE_LIMIT_MAX_WAIT_SECS, is_valid_reset_epoch, now_unix_secs};

/// Parses a quota reset time (Unix seconds) from an agent error or reply relative to `now`.
///
/// Supports:
/// - Pipe-delimited Unix timestamps (`Claude AI usage limit reached|1741234567`)
/// - ISO-8601 / RFC-3339 timestamps (`2026-04-12T15:00:00Z`, `2026-04-12 15:00 UTC`)
/// - Relative durations after retry/reset cues (`try again in 45 minutes`, `resets in 2h 15m`)
/// - Absolute clock times and dates (`resets 5pm (Europe/Berlin)`, `resets Oct 15, 5:30pm (UTC)`,
///   `try again at 3:45 PM`, `try again tomorrow at 9:00 AM`, `resets at 17:00 CET`)
#[must_use]
pub fn parse_reset_time_from_text(text: &str, now: &ZonedDateTime) -> Option<u64> {
    let now_secs = now_unix_secs(now)?;
    if let Some(secs) = parse_pipe_epoch(text)
        && is_valid_reset_epoch(secs, now_secs)
    {
        return Some(secs);
    }
    if let Some(secs) = parse_iso_timestamp_in_text(text, now, now_secs) {
        return Some(secs);
    }
    parse_cue_phrases(text, now, now_secs)
}

/// Parses `|<epoch_secs_or_millis>` (used by Claude CLI usage limit messages).
fn parse_pipe_epoch(text: &str) -> Option<u64> {
    for (idx, _) in text.match_indices('|') {
        let rest = text.get(idx + 1..)?.trim_start();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.len() == 10 || digits.len() == 13 {
            let num = digits.parse::<u64>().ok()?;
            return Some(if digits.len() == 13 { num / 1000 } else { num });
        }
    }
    None
}

/// Scans `text` for a future ISO-8601 date-time (`YYYY-MM-DD[T ]HH:MM[:SS][.fff][Z|±HH:MM| UTC]`).
///
/// Requires `secs > now_secs` so log-prefix timestamps emitted at the time of the error are
/// skipped rather than mistaken for a quota reset time.
fn parse_iso_timestamp_in_text(text: &str, now: &ZonedDateTime, now_secs: u64) -> Option<u64> {
    let bytes = text.as_bytes();
    for (start, _) in text.char_indices() {
        let Some(slice) = text.get(start..) else {
            continue;
        };
        if !starts_with_iso_date(slice) {
            continue;
        }
        if start > 0 && bytes.get(start - 1).is_some_and(u8::is_ascii_alphanumeric) {
            continue;
        }
        if let Some(secs) = parse_iso_at_start(slice, now)
            && secs > now_secs
            && is_valid_reset_epoch(secs, now_secs)
        {
            return Some(secs);
        }
    }
    None
}

fn starts_with_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 16
        && b.get(0..4)
            .is_some_and(|y| y.iter().all(u8::is_ascii_digit))
        && b.get(4) == Some(&b'-')
        && b.get(5..7)
            .is_some_and(|m| m.iter().all(u8::is_ascii_digit))
        && b.get(7) == Some(&b'-')
        && b.get(8..10)
            .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
        && matches!(b.get(10), Some(b'T' | b't' | b' '))
        && b.get(11..13)
            .is_some_and(|h| h.iter().all(u8::is_ascii_digit))
        && b.get(13) == Some(&b':')
        && b.get(14..16)
            .is_some_and(|m| m.iter().all(u8::is_ascii_digit))
}

fn parse_iso_at_start(slice: &str, now: &ZonedDateTime) -> Option<u64> {
    let year: i16 = slice.get(0..4)?.parse().ok()?;
    let month: i8 = slice.get(5..7)?.parse().ok()?;
    let day: i8 = slice.get(8..10)?.parse().ok()?;
    let hour: i8 = slice.get(11..13)?.parse().ok()?;
    let minute: i8 = slice.get(14..16)?.parse().ok()?;
    let mut pos = 16;
    let second: i8 = if slice.get(pos..pos + 1) == Some(":")
        && slice
            .get(pos + 1..pos + 3)
            .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
    {
        let sec = slice.get(pos + 1..pos + 3)?.parse().ok()?;
        pos += 3;
        sec
    } else {
        0
    };
    if slice.get(pos..pos + 1) == Some(".") {
        pos += 1;
        while slice.as_bytes().get(pos).is_some_and(u8::is_ascii_digit) {
            pos += 1;
        }
    }
    let raw_tail = slice.get(pos..)?;
    let attached_offset = raw_tail.starts_with('+') || raw_tail.starts_with('-');
    let tail = raw_tail.trim_start();
    let tz = match parse_leading_timezone(tail) {
        Some(tz) => tz,
        None if attached_offset => return None,
        None => now.time_zone().clone(),
    };
    let civil = Date::new(year, month, day).ok()?;
    let time = Time::new(hour, minute, second, 0).ok()?;
    let zoned = civil.to_datetime(time).to_zoned_datetime(tz).ok()?;
    u64::try_from(zoned.timestamp().as_second()).ok()
}

fn parse_leading_timezone(tail: &str) -> Option<TimeZone> {
    if tail.starts_with('Z') || tail.starts_with('z') {
        let next = tail.as_bytes().get(1);
        if next.is_none_or(|b| !b.is_ascii_alphanumeric()) {
            return Some(TimeZone::UTC);
        }
    }
    let token = take_tz_token(tail)?;
    parse_timezone_token(token)
}

fn take_tz_token(s: &str) -> Option<&str> {
    let s = s.trim_start();
    if let Some(rest) = s.strip_prefix('(') {
        let end = rest.find(')')?;
        return rest.get(..end).map(str::trim).filter(|t| !t.is_empty());
    }
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '+' | '-' | ':')))
        .unwrap_or(s.len());
    let token = s.get(..end)?.trim_end_matches(['.', ',', ';', ':', ')']);
    (!token.is_empty()).then_some(token)
}

/// Scans `text` for reset/retry cues and parses the duration or clock time right after them.
fn parse_cue_phrases(text: &str, now: &ZonedDateTime, now_secs: u64) -> Option<u64> {
    const CUES: &[(&str, bool)] = &[
        ("resets in", true),
        ("reset in", true),
        ("try again in", true),
        ("retry in", true),
        ("retry after", true),
        ("available again in", true),
        ("available in", true),
        ("continue in", true),
        ("resume in", true),
        ("back in", true),
        ("again in", true),
        ("please wait", true),
        ("resets at", false),
        ("resets on", false),
        ("resets", false),
        ("reset at", false),
        ("reset on", false),
        ("reset", false),
        ("try again at", false),
        ("try again on", false),
        ("try again after", false),
        ("try again", false),
        ("retry at", false),
        ("retry on", false),
        ("available again at", false),
        ("available again on", false),
        ("available at", false),
        ("available after", false),
        ("continue at", false),
        ("continue after", false),
        ("resume at", false),
        ("resume after", false),
        ("back at", false),
        ("wait until", false),
        ("again at", false),
        ("again after", false),
        ("until", false),
        ("wait", true),
    ];
    let lower = text.to_ascii_lowercase();

    let mut matches: Vec<(usize, usize, bool)> = Vec::new();
    for &(cue, duration_first) in CUES {
        let mut search_from = 0;
        while let Some(rel) = lower.get(search_from..).and_then(|s| s.find(cue)) {
            let start = search_from + rel;
            let end = start + cue.len();
            if is_word_boundary(&lower, start, end) {
                matches.push((start, end, duration_first));
            }
            search_from = end;
        }
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

    for (_, end, duration_first) in matches {
        let Some(raw_after) = text.get(end..) else {
            continue;
        };
        let clause = trim_to_clause(raw_after);
        if clause.is_empty() {
            continue;
        }
        if duration_first
            && let Some(secs) = parse_relative_duration_secs(clause)
            && secs > 0
            && secs <= USAGE_LIMIT_MAX_WAIT_SECS
        {
            return Some(now_secs.saturating_add(secs));
        }
        if let Some(secs) = parse_relative_after_prefix(clause)
            && secs > 0
            && secs <= USAGE_LIMIT_MAX_WAIT_SECS
        {
            return Some(now_secs.saturating_add(secs));
        }
        if !duration_first
            && let Some(secs) = parse_absolute_clause(clause, now)
            && is_valid_reset_epoch(secs, now_secs)
        {
            return Some(secs);
        }
    }
    None
}

fn is_word_boundary(text: &str, start: usize, end: usize) -> bool {
    let before_ok = start == 0
        || text
            .get(..start)
            .and_then(|s| s.chars().next_back())
            .is_none_or(|c| !c.is_ascii_alphanumeric());
    let after_ok = text
        .get(end..)
        .and_then(|s| s.chars().next())
        .is_none_or(|c| !c.is_ascii_alphanumeric());
    before_ok && after_ok
}

/// Truncates a post-cue slice at the end of its sentence/line without cutting `a.m.`/`p.m.`.
fn trim_to_clause(raw: &str) -> &str {
    let trimmed =
        raw.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '·' | '-'));
    let mut end = trimmed.len();
    for (idx, ch) in trimmed.char_indices() {
        if matches!(ch, '\n' | '\r' | ';' | '!') {
            end = idx;
            break;
        }
        if ch == '.' {
            let next = trimmed.get(idx + 1..).and_then(|s| s.chars().next());
            let prev = trimmed.get(..idx).and_then(|s| s.chars().next_back());
            let is_meridiem_dot = matches!(prev, Some('a' | 'A' | 'p' | 'P' | 'm' | 'M'))
                && matches!(next, Some('m' | 'M' | ' ' | ')' | ',') | None);
            let before = trimmed.get(..idx).unwrap_or_default();
            let is_date_dot =
                next.is_some_and(char::is_whitespace) && is_dotted_date_prefix(before);
            if !is_meridiem_dot && !is_date_dot && next.is_none_or(char::is_whitespace) {
                end = idx;
                break;
            }
        }
    }
    trimmed.get(..end).unwrap_or(trimmed).trim()
}

fn parse_relative_after_prefix(clause: &str) -> Option<u64> {
    let lower = clause.to_ascii_lowercase();
    for prefix in ["in ", "after "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return parse_relative_duration_secs(rest);
        }
    }
    None
}

/// Parses a duration such as `"2 hours and 15 minutes"`, `"1h 30m"`, `"45m"`, `"2h15m"`, `"90s"`.
fn parse_relative_duration_secs(raw: &str) -> Option<u64> {
    let mut rest = raw.trim_start();
    for approx in ["about ", "around ", "approximately ", "approx ", "~"] {
        if let Some(stripped) = strip_prefix_ignore_ascii_case(rest, approx) {
            rest = stripped.trim_start();
        }
    }
    let mut total_secs: u64 = 0;
    let mut matched_any = false;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        if let Some(stripped) = strip_prefix_ignore_ascii_case(rest, "and")
            && stripped.chars().next().is_some_and(char::is_whitespace)
        {
            rest = stripped.trim_start();
        }
        let digit_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digit_len == 0 {
            break;
        }
        let value: u64 = rest.get(..digit_len)?.parse().ok()?;
        let after_num = rest.get(digit_len..)?.trim_start();
        let unit_len = after_num
            .bytes()
            .take_while(u8::is_ascii_alphabetic)
            .count();
        if unit_len == 0 {
            break;
        }
        let unit = after_num.get(..unit_len)?;
        let Some(mult) = duration_unit_secs(unit) else {
            break;
        };
        total_secs = total_secs.saturating_add(value.saturating_mul(mult));
        matched_any = true;
        rest = after_num.get(unit_len..)?;
    }
    matched_any.then_some(total_secs)
}

fn duration_unit_secs(unit: &str) -> Option<u64> {
    match unit.to_ascii_lowercase().as_str() {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(1),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(60),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(3600),
        "d" | "day" | "days" => Some(86_400),
        _ => None,
    }
}
