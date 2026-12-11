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
fn parses_iso8601_timestamps_with_explicit_timezone_offsets() {
    assert_eq!(
        parse_reset_epoch_secs("1970-01-01T02:00:00+00:00"),
        Some(7_200)
    );
    assert_eq!(
        parse_reset_epoch_secs("1970-01-01T04:00:00.123456+02:00"),
        Some(7_200)
    );
    assert_eq!(
        parse_reset_epoch_secs("1970-01-01T01:00:00-01:00"),
        Some(7_200)
    );
    assert_eq!(
        parse_reset_epoch_secs("1970-01-01T03:30:00+0130"),
        Some(7_200)
    );
    assert_eq!(parse_reset_epoch_secs("1970-01-01T00:00:00+02:00"), None);
    assert_eq!(parse_reset_epoch_secs("1970-01-01T02:00:00+99:00"), None);
}

#[test]
fn short_label_strips_generic_suffix_and_preserves_scoped_names() {
    let make = |label: &str| UsageWindow {
        label: label.to_owned(),
        used_percent: 10.0,
        reset_at: None,
    };
    assert_eq!(make("5h Window").short_label(), "5h");
    assert_eq!(make("7d Limit").short_label(), "7d");
    assert_eq!(make("Monthly Limit").short_label(), "Monthly");
    assert_eq!(make("Opus 7d Limit").short_label(), "Opus 7d");
    assert_eq!(make("Claude/GPT 5h Window").short_label(), "Claude/GPT 5h");
    assert_eq!(make("Auto Monthly").short_label(), "Auto Monthly");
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
