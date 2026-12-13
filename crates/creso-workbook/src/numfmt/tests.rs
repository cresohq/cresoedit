use proptest::prelude::*;

use super::*;

#[test]
fn classifies_number_formats() {
    assert_eq!(builtin_kind(14), NumberKind::Date);
    assert_eq!(builtin_kind(22), NumberKind::DateTime);
    assert_eq!(builtin_kind(21), NumberKind::Time);
    assert_eq!(builtin_kind(10), NumberKind::Percent);
    assert_eq!(builtin_kind(0), NumberKind::General);
    assert_eq!(code_kind("yyyy-mm-dd"), NumberKind::Date);
    assert_eq!(code_kind("dd/mm/yyyy hh:mm"), NumberKind::DateTime);
    assert_eq!(code_kind("[h]:mm:ss"), NumberKind::Time);
    assert_eq!(code_kind("mmm"), NumberKind::Date);
    assert_eq!(code_kind("0.00%"), NumberKind::Percent);
    assert_eq!(code_kind("[Red]#,##0.00;\"days\""), NumberKind::General);
    assert_eq!(code_kind("#,##0 \"days\""), NumberKind::General);
    assert_eq!(code_kind("[$-409]General"), NumberKind::General);
    assert_eq!(code_kind("@"), NumberKind::Text);
}

#[test]
fn shows_numbers_like_general() {
    assert_eq!(general(42.0), "42");
    assert_eq!(general(-3.5), "-3.5");
    assert_eq!(general(0.1 + 0.2), "0.3");
    assert_eq!(general(123.456), "123.456");
    assert_eq!(general(1e20), "1E+20");
    assert_eq!(general(1.5e-12), "1.5E-12");
    assert_eq!(format_number(0.25, NumberKind::Percent, false), "25%");
}

#[test]
fn converts_dates_in_both_systems() {
    assert_eq!(
        format_number(45_322.0, NumberKind::Date, false),
        "2024-01-31"
    );
    assert_eq!(
        format_number(45_322.354_166_666_664, NumberKind::DateTime, false),
        "2024-01-31 08:30"
    );
    assert_eq!(format_number(0.5, NumberKind::Time, false), "12:00:00");
    assert_eq!(format_number(1.0, NumberKind::Date, false), "1900-01-01");
    assert_eq!(format_number(60.0, NumberKind::Date, false), "1900-02-29");
    assert_eq!(format_number(61.0, NumberKind::Date, false), "1900-03-01");
    assert_eq!(format_number(0.0, NumberKind::Date, true), "1904-01-01");
    assert_eq!(format_number(-1.0, NumberKind::Date, false), "-1");
    assert_eq!(
        format_number(2_958_000.0, NumberKind::Date, true),
        "2958000"
    );
}

#[test]
fn parses_typed_dates_and_numbers() {
    let parsed = parse_iso_date("2024-01-31 08:30");
    assert!(parsed.is_some_and(|(parts, time)| time && parts.hour == 8 && parts.minute == 30));
    assert_eq!(parse_iso_date("2024-1-31"), None);
    assert_eq!(
        parse_iso_date("2024-02-30").and_then(|(p, _)| parts_to_serial(p, false)),
        None
    );
    let serial = parse_iso_date("2024-01-31").and_then(|(parts, _)| parts_to_serial(parts, false));
    assert_eq!(serial, Some(45_322.0));
    assert_eq!(plain_number("42"), Some(42.0));
    assert_eq!(plain_number("-0.5"), Some(-0.5));
    assert_eq!(plain_number("007"), None);
    assert_eq!(plain_number("1e5"), None);
    assert_eq!(plain_number("+1"), None);
    assert_eq!(plain_number("1."), None);
    assert_eq!(plain_number("1234567890123456"), None);
    assert_eq!(plain_number("100000000000000000000"), Some(1e20));
    assert_eq!(plain_number("0.000000000000000000001"), Some(1e-21));
    assert_eq!(editable_number(0.1 + 0.2), "0.3");
    assert_eq!(editable_number(10.0 / 3.0), "3.33333333333333");
    assert_eq!(editable_number(1_234_567_890_123_456.0), "1234567890123460");
    assert_eq!(editable_number(-0.0), "0");
}

proptest! {
    #[test]
    fn editable_numbers_read_back_as_typed(value in -1e300f64..1e300) {
        let text = editable_number(value);
        let back = plain_number(&text);
        prop_assert!(back.is_some(), "{text}");
        prop_assert_eq!(back.map(editable_number), Some(text));
    }

    #[test]
    fn date_serials_round_trip(days in 61u32..2_957_003, seconds in 0u32..86_400, date1904 in any::<bool>()) {
        let serial = f64::from(days) + f64::from(seconds) / 86_400.0;
        let parts = serial_to_parts(serial, date1904);
        prop_assert!(parts.is_some());
        if let Some(parts) = parts {
            let back = parts_to_serial(parts, date1904);
            prop_assert!(back.is_some_and(|back| (back - serial).abs() < 1e-6));
        }
    }
}
