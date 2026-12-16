//! Clock-time, calendar-date, and timezone parsing for quota reset clauses.

use jiff::civil::{Date, Time};
use jiff::tz::{Offset, TimeZone};
use jiff::{Timestamp, ToSpan, ZonedDateTime};

#[derive(Debug, Clone, Copy)]
enum DateSpec {
    Today,
    Tomorrow,
    MonthDay {
        month: i8,
        day: i8,
        year: Option<i16>,
    },
}

#[derive(Clone, Copy)]
enum Meridiem {
    Am,
    Pm,
}

/// Parses an absolute reset clause such as:
/// - `5pm (Europe/Berlin)`
/// - `Oct 15, 5:30pm (America/New_York)`
/// - `15 Oct at 17:00 UTC`
/// - `tomorrow at 9:00 AM`
/// - `3:45 PM`
/// - `17:00 CET`
pub(super) fn parse_absolute_clause(clause: &str, now: &ZonedDateTime) -> Option<u64> {
    let tokens = tokenize_clause(clause);
    if tokens.is_empty() {
        return None;
    }

    let mut idx = 0;
    while idx < tokens.len() && is_filler_word(tokens.get(idx).map(String::as_str)?) {
        idx += 1;
    }

    let mut date_spec: Option<DateSpec> = None;
    let mut parsed_time: Option<Time> = None;
    let mut tz: Option<TimeZone> = None;

    if let Some((spec, consumed)) = parse_date_at(&tokens, idx) {
        date_spec = Some(spec);
        idx += consumed;
        while idx < tokens.len() && is_filler_word(tokens.get(idx).map(String::as_str)?) {
            idx += 1;
        }
    }

    if let Some((time, consumed)) = parse_time_at(&tokens, idx) {
        parsed_time = Some(time);
        idx += consumed;
    }
    let time = parsed_time?;

    let mut scans = 0;
    while idx < tokens.len() && scans < 4 {
        scans += 1;
        let tok = tokens.get(idx).map(String::as_str)?;
        if is_filler_word(tok) {
            idx += 1;
            continue;
        }
        if tz.is_none()
            && let Some(parsed_tz) = parse_timezone_token(tok)
        {
            tz = Some(parsed_tz);
            idx += 1;
            continue;
        }
        if date_spec.is_none()
            && let Some((spec, consumed)) = parse_date_at(&tokens, idx)
        {
            date_spec = Some(spec);
            idx += consumed;
            continue;
        }
        break;
    }

    let target_tz = tz.unwrap_or_else(|| now.time_zone().clone());
    let now_in_tz = now.with_time_zone(target_tz.clone());
    let resolved = resolve_date_and_time(date_spec, time, &now_in_tz, &target_tz)?;
    u64::try_from(resolved.timestamp().as_second()).ok()
}

/// Returns `true` when the word ending right before `.` is an abbreviated month (`Oct.`) or an
/// ordinal day (`15.`), so sentence splitting does not truncate `"Oct. 15, 5:30pm"` or `"15. Dec"`.
pub(super) fn is_dotted_date_prefix(before_dot: &str) -> bool {
    let word = before_dot
        .rsplit(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | '·' | '-'))
        .next()
        .unwrap_or_default();
    parse_month(word).is_some() || parse_day_of_month(word).is_some()
}

pub(super) fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| s.get(prefix.len()..))
        .flatten()
}

pub(super) fn parse_timezone_token(token: &str) -> Option<TimeZone> {
    let trimmed = token.trim().trim_matches(['(', ')', '.', ',']);
    if trimmed.is_empty() {
        return None;
    }
    if let Some(offset) = parse_numeric_offset(trimmed) {
        return Some(TimeZone::fixed(offset));
    }
    if let Some(tz) = parse_tz_abbreviation(trimmed) {
        return Some(tz);
    }
    if trimmed.contains('/') {
        return TimeZone::get(trimmed).ok();
    }
    None
}

fn tokenize_clause(clause: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = clause.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        if ch.is_whitespace() || ch == ',' {
            continue;
        }
        if ch == '(' {
            let mut end = clause.len();
            for (idx, c) in chars.by_ref() {
                if c == ')' {
                    end = idx + 1;
                    break;
                }
            }
            if let Some(group) = clause.get(start..end) {
                let inner = group.trim_matches(['(', ')']).trim();
                if !inner.is_empty() {
                    tokens.push(inner.to_owned());
                }
            }
            continue;
        }
        let mut end = start + ch.len_utf8();
        while let Some(&(idx, c)) = chars.peek() {
            if c.is_whitespace() || matches!(c, ',' | '(' | ')') {
                break;
            }
            end = idx + c.len_utf8();
            chars.next();
        }
        if let Some(raw) = clause.get(start..end) {
            let cleaned = raw.trim_end_matches([',', ';', ')']);
            if !cleaned.is_empty() {
                tokens.push(cleaned.to_owned());
            }
        }
    }
    tokens
}

fn is_filler_word(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "at" | "on" | "around" | "by" | "after" | "until" | "about" | "·" | "-"
    )
}

fn parse_date_at(tokens: &[String], idx: usize) -> Option<(DateSpec, usize)> {
    let first = tokens.get(idx)?.as_str();
    let lower = first.to_ascii_lowercase();
    if lower == "today" {
        return Some((DateSpec::Today, 1));
    }
    if lower == "tomorrow" {
        return Some((DateSpec::Tomorrow, 1));
    }

    if let Some(month) = parse_month(first) {
        let day_tok = tokens.get(idx + 1)?;
        let day = parse_day_of_month(day_tok)?;
        let (year, extra) = parse_optional_year(tokens.get(idx + 2));
        return Some((DateSpec::MonthDay { month, day, year }, 2 + extra));
    }

    if let Some(day) = parse_day_of_month(first)
        && let Some(month_tok) = tokens.get(idx + 1)
        && let Some(month) = parse_month(month_tok)
    {
        let (year, extra) = parse_optional_year(tokens.get(idx + 2));
        return Some((DateSpec::MonthDay { month, day, year }, 2 + extra));
    }

    None
}

fn parse_optional_year(token: Option<&String>) -> (Option<i16>, usize) {
    let Some(tok) = token else {
        return (None, 0);
    };
    let trimmed = tok.trim_end_matches('.');
    if trimmed.len() == 4
        && trimmed.bytes().all(|b| b.is_ascii_digit())
        && let Ok(year) = trimmed.parse::<i16>()
        && (2020..=2100).contains(&year)
    {
        return (Some(year), 1);
    }
    (None, 0)
}

fn parse_day_of_month(token: &str) -> Option<i8> {
    let trimmed = token.trim_end_matches('.');
    let lower = trimmed.to_ascii_lowercase();
    let stripped = lower
        .strip_suffix("st")
        .or_else(|| lower.strip_suffix("nd"))
        .or_else(|| lower.strip_suffix("rd"))
        .or_else(|| lower.strip_suffix("th"))
        .unwrap_or(&lower);
    if stripped.is_empty() || !stripped.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let day: i8 = stripped.parse().ok()?;
    (1..=31).contains(&day).then_some(day)
}

fn parse_month(token: &str) -> Option<i8> {
    match token.trim_end_matches('.').to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn parse_meridiem_token(token: &str) -> Option<Meridiem> {
    match token.trim_end_matches('.').to_ascii_lowercase().as_str() {
        "am" | "a.m" => Some(Meridiem::Am),
        "pm" | "p.m" => Some(Meridiem::Pm),
        _ => None,
    }
}

fn parse_time_at(tokens: &[String], idx: usize) -> Option<(Time, usize)> {
    let tok = tokens.get(idx)?.as_str();
    let lower = tok.to_ascii_lowercase();

    let (core, inline_meridiem) = strip_inline_meridiem(&lower);

    let (meridiem, consumed) = if inline_meridiem.is_some() {
        (inline_meridiem, 1)
    } else if let Some(next) = tokens.get(idx + 1).and_then(|t| parse_meridiem_token(t)) {
        (Some(next), 2)
    } else {
        (None, 1)
    };

    let (raw_hour, minute, second) = if let Some((h_str, rest)) = core.split_once(':') {
        let h: u8 = parse_digits_u8(h_str)?;
        let (m, s) = if let Some((m_str, s_str)) = rest.split_once(':') {
            (parse_digits_u8(m_str)?, parse_digits_u8(s_str)?)
        } else {
            (parse_digits_u8(rest)?, 0)
        };
        if m > 59 || s > 59 {
            return None;
        }
        (h, m, s)
    } else {
        meridiem?;
        (parse_digits_u8(core)?, 0, 0)
    };

    let hour = match meridiem {
        Some(Meridiem::Am) => {
            if !(1..=12).contains(&raw_hour) {
                return None;
            }
            if raw_hour == 12 { 0 } else { raw_hour }
        }
        Some(Meridiem::Pm) => {
            if !(1..=12).contains(&raw_hour) {
                return None;
            }
            if raw_hour == 12 { 12 } else { raw_hour + 12 }
        }
        None => {
            if raw_hour > 23 {
                return None;
            }
            raw_hour
        }
    };

    let time = Time::new(
        i8::try_from(hour).ok()?,
        i8::try_from(minute).ok()?,
        i8::try_from(second).ok()?,
        0,
    )
    .ok()?;
    Some((time, consumed))
}

fn strip_inline_meridiem(lower: &str) -> (&str, Option<Meridiem>) {
    for (suffix, meridiem) in [
        ("a.m.", Meridiem::Am),
        ("a.m", Meridiem::Am),
        ("am.", Meridiem::Am),
        ("am", Meridiem::Am),
        ("p.m.", Meridiem::Pm),
        ("p.m", Meridiem::Pm),
        ("pm.", Meridiem::Pm),
        ("pm", Meridiem::Pm),
    ] {
        if let Some(core) = lower.strip_suffix(suffix) {
            return (core, Some(meridiem));
        }
    }
    (lower, None)
}

fn parse_digits_u8(s: &str) -> Option<u8> {
    if s.is_empty() || s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse_tz_abbreviation(abbr: &str) -> Option<TimeZone> {
    let fixed_hours = |hours: i32| Offset::from_seconds(hours * 3600).ok().map(TimeZone::fixed);
    let fixed_mins = |mins: i32| Offset::from_seconds(mins * 60).ok().map(TimeZone::fixed);
    match abbr.to_ascii_uppercase().as_str() {
        "UTC" | "GMT" | "Z" => Some(TimeZone::UTC),
        "CET" | "BST" | "WEST" => fixed_hours(1),
        "CEST" | "EET" => fixed_hours(2),
        "EEST" => fixed_hours(3),
        "IST" => fixed_mins(330),
        "JST" | "KST" => fixed_hours(9),
        "AEST" => fixed_hours(10),
        "AEDT" => fixed_hours(11),
        "EST" | "CDT" => fixed_hours(-5),
        "EDT" => fixed_hours(-4),
        "CST" | "MDT" => fixed_hours(-6),
        "MST" | "PDT" => fixed_hours(-7),
        "PST" => fixed_hours(-8),
        "ET" => TimeZone::get("America/New_York").ok(),
        "CT" => TimeZone::get("America/Chicago").ok(),
        "MT" => TimeZone::get("America/Denver").ok(),
        "PT" => TimeZone::get("America/Los_Angeles").ok(),
        _ => None,
    }
}

fn parse_numeric_offset(raw: &str) -> Option<Offset> {
    let rest = strip_prefix_ignore_ascii_case(raw, "UTC")
        .or_else(|| strip_prefix_ignore_ascii_case(raw, "GMT"))
        .unwrap_or(raw);
    let (sign, digits) = if let Some(r) = rest.strip_prefix('+') {
        (1_i32, r)
    } else {
        (-1_i32, rest.strip_prefix('-')?)
    };
    let (hours, mins): (u8, u8) = if let Some((h, m)) = digits.split_once(':') {
        if m.len() != 2 {
            return None;
        }
        (parse_digits_u8(h)?, parse_digits_u8(m)?)
    } else if digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()) {
        (
            parse_digits_u8(digits.get(0..2)?)?,
            parse_digits_u8(digits.get(2..4)?)?,
        )
    } else {
        (parse_digits_u8(digits)?, 0)
    };
    if hours > 14 || mins > 59 {
        return None;
    }
    let total_secs = i32::from(hours) * 3600 + i32::from(mins) * 60;
    Offset::from_seconds(sign * total_secs).ok()
}

fn resolve_date_and_time(
    date_spec: Option<DateSpec>,
    time: Time,
    now_in_tz: &ZonedDateTime,
    target_tz: &TimeZone,
) -> Option<ZonedDateTime> {
    let build = |d: Date| {
        d.to_datetime(time)
            .to_zoned_datetime(target_tz.clone())
            .ok()
    };
    match date_spec {
        Some(DateSpec::Today) => build(now_in_tz.date()),
        Some(DateSpec::Tomorrow) => build(now_in_tz.date().tomorrow().ok()?),
        Some(DateSpec::MonthDay {
            month,
            day,
            year: Some(year),
        }) => build(Date::new(year, month, day).ok()?),
        Some(DateSpec::MonthDay {
            month,
            day,
            year: None,
        }) => {
            let this_year = now_in_tz.year();
            if let Ok(d) = Date::new(this_year, month, day)
                && let Some(candidate) = build(d)
                && candidate.timestamp()
                    >= now_in_tz
                        .timestamp()
                        .checked_sub(60.seconds())
                        .unwrap_or(Timestamp::MIN)
            {
                return Some(candidate);
            }
            let next_year = Date::new(this_year.saturating_add(1), month, day).ok()?;
            build(next_year)
        }
        None => {
            let today = build(now_in_tz.date())?;
            if today.timestamp() > now_in_tz.timestamp() {
                Some(today)
            } else {
                build(now_in_tz.date().tomorrow().ok()?)
            }
        }
    }
}
