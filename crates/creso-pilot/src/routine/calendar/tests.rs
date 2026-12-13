use proptest::prelude::*;

use super::{CivilDate, TimeOfDay, Weekday, WeekdaySet, days_in_month};

fn date(year: i32, month: u8, day: u8) -> Result<CivilDate, String> {
    CivilDate::new(year, month, day).ok_or_else(|| format!("{year}-{month}-{day} is invalid"))
}

#[test]
fn validates_dates() {
    assert!(CivilDate::new(2027, 2, 29).is_none());
    assert!(CivilDate::new(2028, 2, 29).is_some());
    assert!(CivilDate::new(2100, 2, 29).is_none());
    assert!(CivilDate::new(2000, 2, 29).is_some());
    assert!(CivilDate::new(2026, 4, 31).is_none());
    assert!(CivilDate::new(2026, 13, 1).is_none());
    assert!(CivilDate::new(2026, 1, 0).is_none());
    assert_eq!(days_in_month(2026, 12), 31);
}

#[test]
fn epoch_days_and_weekdays() -> Result<(), String> {
    assert_eq!(date(1970, 1, 1)?.epoch_day(), 0);
    assert_eq!(date(1970, 1, 1)?.weekday(), Weekday::Thursday);
    assert_eq!(date(2026, 12, 13)?.weekday(), Weekday::Sunday);
    assert_eq!(date(2026, 12, 14)?.weekday(), Weekday::Monday);
    assert_eq!(date(1969, 12, 31)?.epoch_day(), -1);
    assert_eq!(date(2026, 12, 31)?.add_days(1), Some(date(2027, 1, 1)?));
    Ok(())
}

#[test]
fn parses_and_formats() -> Result<(), String> {
    let parsed = CivilDate::parse(" 2027-03-05 ").ok_or("no date")?;
    assert_eq!(parsed, date(2027, 3, 5)?);
    assert_eq!(parsed.to_string(), "2027-03-05");
    assert_eq!(parsed.month_day_label(), "March 5");
    assert_eq!(parsed.long_label(), "March 5, 2027");
    assert!(CivilDate::parse("2027-02-30").is_none());
    assert!(CivilDate::parse("tomorrow").is_none());
    Ok(())
}

#[test]
fn weekday_sets() {
    let set = WeekdaySet::single(Weekday::Monday).toggled(Weekday::Friday);
    assert!(set.contains(Weekday::Friday));
    assert_eq!(set.len(), 2);
    assert_eq!(
        set.days().collect::<Vec<_>>(),
        vec![Weekday::Monday, Weekday::Friday]
    );
    assert!(
        set.toggled(Weekday::Monday)
            .toggled(Weekday::Friday)
            .is_empty()
    );
    assert_eq!(WeekdaySet::WORKDAYS.len(), 5);
    assert!(!WeekdaySet::WORKDAYS.contains(Weekday::Saturday));
}

#[test]
fn times_of_day() {
    assert!(TimeOfDay::new(24, 0).is_none());
    assert!(TimeOfDay::new(23, 60).is_none());
    let morning = TimeOfDay { hour: 8, minute: 5 };
    assert_eq!(morning.label(false), "08:05");
    assert_eq!(morning.label(true), "8:05 AM");
    assert_eq!(TimeOfDay { hour: 0, minute: 0 }.label(true), "12:00 AM");
    assert_eq!(
        TimeOfDay {
            hour: 12,
            minute: 30
        }
        .label(true),
        "12:30 PM"
    );
}

proptest! {
    #[test]
    fn epoch_days_round_trip(days in -1_000_000_i64..1_000_000) {
        let date = CivilDate::from_epoch_day(days);
        prop_assert!(date.is_some());
        if let Some(date) = date {
            prop_assert_eq!(date.epoch_day(), days);
            let next = date.add_days(1);
            prop_assert!(next.is_some_and(|next| next > date));
            prop_assert_eq!(
                next.map(CivilDate::weekday).map(Weekday::index),
                Some((date.weekday().index() + 1) % 7)
            );
        }
    }
}
