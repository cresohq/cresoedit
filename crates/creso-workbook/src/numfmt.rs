//! Number formats as far as the grid needs them: whether a number is a date, time, or
//! percentage, how it is shown, and how typed text becomes a cell value.

/// How a number format shows a number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NumberKind {
    #[default]
    General,
    Date,
    DateTime,
    Time,
    Percent,
    /// The `@` text format.
    Text,
}

impl NumberKind {
    pub const fn is_date(self) -> bool {
        matches!(self, Self::Date | Self::DateTime | Self::Time)
    }
}

/// The kind of a built-in number format id.
pub(crate) const fn builtin_kind(id: u32) -> NumberKind {
    match id {
        9 | 10 => NumberKind::Percent,
        14..=17 | 27..=31 | 34..=36 | 50..=58 => NumberKind::Date,
        22 => NumberKind::DateTime,
        18..=21 | 32 | 33 | 45..=47 => NumberKind::Time,
        49 => NumberKind::Text,
        _ => NumberKind::General,
    }
}

/// The kind of a custom format code (only the first section counts).
pub(crate) fn code_kind(code: &str) -> NumberKind {
    let mut plain = String::with_capacity(code.len());
    let mut chars = code.chars();
    while let Some(ch) = chars.next() {
        match ch {
            ';' => break,
            '"' => {
                for inner in chars.by_ref() {
                    if inner == '"' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                let mut inner = String::new();
                for next in chars.by_ref() {
                    if next == ']' {
                        break;
                    }
                    inner.push(next);
                }
                // Elapsed time ([h], [mm], [ss]) counts; colors and locales do not.
                if inner
                    .chars()
                    .all(|ch| matches!(ch, 'h' | 'H' | 'm' | 'M' | 's' | 'S'))
                {
                    plain.push_str(&inner);
                }
            }
            ch => plain.push(ch.to_ascii_lowercase()),
        }
    }
    let has = |needle: char| plain.contains(needle);
    let date = has('d') || has('y');
    let time = has('h') || has('s');
    if date && time {
        NumberKind::DateTime
    } else if date || (has('m') && !time && !plain.contains("general")) {
        NumberKind::Date
    } else if time {
        NumberKind::Time
    } else if has('%') {
        NumberKind::Percent
    } else if plain.trim() == "@" {
        NumberKind::Text
    } else {
        NumberKind::General
    }
}

/// `value` as Excel's General format shows it (about 11 significant digits).
pub fn general(value: f64) -> String {
    if !value.is_finite() {
        return "#NUM!".into();
    }
    if value == 0.0 {
        return "0".into();
    }
    if value.fract() == 0.0 && value.abs() < 1e15 {
        return format!("{value:.0}");
    }
    #[expect(clippy::cast_possible_truncation, reason = "log10 of a finite f64")]
    let magnitude = value.abs().log10().floor() as i32;
    if !(-9..11).contains(&magnitude) {
        return trim_exponent(&format!("{value:.5E}"));
    }
    let decimals = usize::try_from((10 - magnitude).clamp(0, 15)).unwrap_or(0);
    trim_zeros(format!("{value:.decimals$}"))
}

fn trim_zeros(mut text: String) -> String {
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

fn trim_exponent(text: &str) -> String {
    let Some((mantissa, exponent)) = text.split_once('E') else {
        return text.to_owned();
    };
    let mantissa = trim_zeros(mantissa.to_owned());
    let (sign, digits) = exponent
        .strip_prefix('-')
        .map_or(("+", exponent), |digits| ("-", digits));
    format!("{mantissa}E{sign}{digits:0>2}")
}

/// A number shown as `kind` says.
pub fn format_number(value: f64, kind: NumberKind, date1904: bool) -> String {
    match kind {
        NumberKind::General | NumberKind::Text => general(value),
        NumberKind::Percent => format!("{}%", general(value * 100.0)),
        NumberKind::Date | NumberKind::DateTime | NumberKind::Time => {
            format_date(value, kind, date1904).unwrap_or_else(|| general(value))
        }
    }
}

/// A date serial as ISO text: `2024-01-31`, `2024-01-31 08:30`, or `08:30:00`.
fn format_date(serial: f64, kind: NumberKind, date1904: bool) -> Option<String> {
    let parts = serial_to_parts(serial, date1904)?;
    let date = format!("{:04}-{:02}-{:02}", parts.year, parts.month, parts.day);
    let time = if parts.second == 0 {
        format!("{:02}:{:02}", parts.hour, parts.minute)
    } else {
        format!("{:02}:{:02}:{:02}", parts.hour, parts.minute, parts.second)
    };
    Some(match kind {
        NumberKind::Time => format!("{:02}:{:02}:{:02}", parts.hour, parts.minute, parts.second),
        NumberKind::DateTime => format!("{date} {time}"),
        _ if parts.hour + parts.minute + parts.second > 0 => format!("{date} {time}"),
        _ => date,
    })
}

/// A date and time split into fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DateParts {
    pub(crate) year: i64,
    pub(crate) month: u32,
    pub(crate) day: u32,
    pub(crate) hour: u32,
    pub(crate) minute: u32,
    pub(crate) second: u32,
}

/// Days from 1970-01-01 to a civil date (proleptic Gregorian).
const fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let month = month as i64;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day count from 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The day count (from 1970-01-01) of serial day 0 in each date system.
const EPOCH_1900: i64 = days_from_civil(1899, 12, 30);
const EPOCH_1904: i64 = days_from_civil(1904, 1, 1);
/// Last serial Excel accepts (9999-12-31).
const MAX_SERIAL: f64 = 2_958_465.0;

/// Splits a date serial into its fields; `None` outside Excel's date range.
pub(crate) fn serial_to_parts(serial: f64, date1904: bool) -> Option<DateParts> {
    if !serial.is_finite() || serial < 0.0 || serial >= MAX_SERIAL + 1.0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "bounded to Excel's date range"
    )]
    let mut days = serial.floor() as i64;
    #[expect(clippy::cast_possible_truncation, reason = "a fraction of one day")]
    let mut seconds = ((serial - serial.floor()) * 86_400.0).round() as i64;
    if seconds >= 86_400 {
        days += 1;
        seconds = 0;
    }
    let (year, month, day) = if date1904 {
        civil_from_days(EPOCH_1904 + days)
    } else if days == 60 {
        // Excel's 1900-02-29, which never existed.
        (1900, 2, 29)
    } else if days < 60 {
        civil_from_days(EPOCH_1900 + days + 1)
    } else {
        civil_from_days(EPOCH_1900 + days)
    };
    if year > 9999 {
        return None;
    }
    let seconds = u32::try_from(seconds).unwrap_or(0);
    Some(DateParts {
        year,
        month,
        day,
        hour: seconds / 3600,
        minute: seconds / 60 % 60,
        second: seconds % 60,
    })
}

/// The serial of a date and time; `None` before the date system starts or after 9999.
pub(crate) fn parts_to_serial(parts: DateParts, date1904: bool) -> Option<f64> {
    if !(1..=12).contains(&parts.month) || parts.day == 0 || parts.year > 9999 {
        return None;
    }
    let (next_year, next_month) = if parts.month == 12 {
        (parts.year + 1, 1)
    } else {
        (parts.year, parts.month + 1)
    };
    let month_days =
        days_from_civil(next_year, next_month, 1) - days_from_civil(parts.year, parts.month, 1);
    if i64::from(parts.day) > month_days
        || parts.hour > 23
        || parts.minute > 59
        || parts.second > 59
    {
        return None;
    }
    let civil = days_from_civil(parts.year, parts.month, parts.day);
    let days = if date1904 {
        civil - EPOCH_1904
    } else if civil < days_from_civil(1900, 3, 1) {
        civil - EPOCH_1900 - 1
    } else {
        civil - EPOCH_1900
    };
    if days < 1 {
        return None;
    }
    let seconds = parts.hour * 3600 + parts.minute * 60 + parts.second;
    #[expect(clippy::cast_precision_loss, reason = "at most 2,958,465 days")]
    let days = days as f64;
    Some(days + f64::from(seconds) / 86_400.0)
}

/// Parses `YYYY-MM-DD` with an optional ` HH:MM` or ` HH:MM:SS`; the flag says whether a time
/// was given.
pub(crate) fn parse_iso_date(text: &str) -> Option<(DateParts, bool)> {
    let (date, time) = match text.split_once([' ', 'T']) {
        Some((date, time)) => (date, Some(time)),
        None => (text, None),
    };
    let mut fields = date.split('-');
    let year = fields.next().filter(|year| year.len() == 4)?.parse().ok()?;
    let month = fields
        .next()
        .filter(|month| month.len() == 2)?
        .parse()
        .ok()?;
    let day = fields.next().filter(|day| day.len() == 2)?.parse().ok()?;
    if fields.next().is_some() {
        return None;
    }
    let (hour, minute, second) = match time {
        Some(time) => {
            let mut fields = time.split(':');
            let hour = fields.next().filter(|hour| hour.len() == 2)?.parse().ok()?;
            let minute = fields
                .next()
                .filter(|minute| minute.len() == 2)?
                .parse()
                .ok()?;
            let second = match fields.next() {
                Some(second) if second.len() == 2 => second.parse().ok()?,
                Some(_) => return None,
                None => 0,
            };
            if fields.next().is_some() {
                return None;
            }
            (hour, minute, second)
        }
        None => (0, 0, 0),
    };
    let parts = DateParts {
        year,
        month,
        day,
        hour,
        minute,
        second,
    };
    Some((parts, time.is_some()))
}

/// `value` as the cell editor shows it: at most 15 significant digits (as Excel keeps them)
/// and no exponent, so [`plain_number`] reads the text back as the same number.
pub(crate) fn editable_number(value: f64) -> String {
    if !value.is_finite() {
        return general(value);
    }
    let rounded = format!("{value:.14e}").parse::<f64>().unwrap_or(value);
    if rounded == 0.0 {
        return "0".into();
    }
    rounded.to_string()
}

/// Whether `text` is a plain decimal number that survives a round trip through `f64`
/// unchanged: no leading zeros, plus sign, exponent, or more than 15 significant digits.
pub(crate) fn plain_number(text: &str) -> Option<f64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let valid = !whole.is_empty()
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && fraction.bytes().all(|byte| byte.is_ascii_digit())
        && digits.contains('.') != fraction.is_empty()
        && !(whole.len() > 1 && whole.starts_with('0'));
    // Digits from the first to the last that is not zero.
    let all: Vec<u8> = whole.bytes().chain(fraction.bytes()).collect();
    let first = all.iter().position(|&digit| digit != b'0');
    let last = all.iter().rposition(|&digit| digit != b'0');
    let significant = first.zip(last).map_or(0, |(first, last)| last - first + 1);
    if !valid || significant > 15 {
        return None;
    }
    text.parse::<f64>().ok().filter(|value| value.is_finite())
}

#[cfg(test)]
mod tests;
