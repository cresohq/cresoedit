//! Dates in the interface language. The language files hold `strftime` patterns, because languages
//! order the parts of a date differently; the weekday is a placeholder, since `jiff` only knows
//! English names.

use creso_i18n::Key;
use jiff::civil::Date;

/// `03 Dec`.
#[must_use]
pub fn day_month(date: Date) -> String {
    formatted(tr_key!("shared.dates.day_month"), date)
}

/// `03 Dec 2025`.
#[must_use]
pub fn day_month_year(date: Date) -> String {
    formatted(tr_key!("shared.dates.day_month_year"), date)
}

/// `December 3`.
#[must_use]
pub fn month_day(date: Date) -> String {
    formatted(tr_key!("shared.dates.month_day"), date)
}

/// `December 3, 2025`.
#[must_use]
pub fn month_day_year(date: Date) -> String {
    formatted(tr_key!("shared.dates.month_day_year"), date)
}

/// `Dec 3, 2025`.
#[must_use]
pub fn short_month_day_year(date: Date) -> String {
    formatted(tr_key!("shared.dates.short_month_day_year"), date)
}

/// `Wed 03 Dec`.
#[must_use]
pub fn weekday_day_month(date: Date) -> String {
    let pattern = tr!("shared.dates.weekday_day_month", weekday = weekday(date));
    date.strftime(&pattern).to_string()
}

/// `Wed, Dec 3`.
#[must_use]
pub fn weekday_month_day(date: Date) -> String {
    let pattern = tr!("shared.dates.weekday_month_day", weekday = weekday(date));
    date.strftime(&pattern).to_string()
}

fn formatted(pattern: Key, date: Date) -> String {
    date.strftime(pattern.text()).to_string()
}

/// `Wed`.
fn weekday(date: Date) -> String {
    creso_i18n::library_text(&date.strftime("%a").to_string()).to_owned()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn english_dates_keep_their_formats() {
        let day = date(2025, 12, 3);
        assert_eq!(day_month(day), "03 Dec");
        assert_eq!(day_month_year(day), "03 Dec 2025");
        assert_eq!(month_day(day), "December 3");
        assert_eq!(month_day_year(day), "December 3, 2025");
        assert_eq!(short_month_day_year(day), "Dec 3, 2025");
        assert_eq!(weekday_day_month(day), "Wed 03 Dec");
        assert_eq!(weekday_month_day(day), "Wed, Dec 3");
    }
}
