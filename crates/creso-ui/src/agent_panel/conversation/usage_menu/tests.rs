use creso_agents::{UsageSnapshot, UsageWindow};

use super::{UsageLevel, UsageRow, headline_window, usage_rows, usage_summary};

fn window(label: &str, used_percent: f32) -> UsageWindow {
    UsageWindow {
        label: label.to_owned(),
        used_percent,
        reset_at: None,
    }
}

fn headline(windows: &[UsageWindow]) -> Option<&str> {
    headline_window(windows).map(UsageWindow::short_label)
}

fn row(label: &str, value: &str, percent: Option<f32>) -> UsageRow {
    UsageRow {
        label: label.to_owned(),
        value: value.to_owned(),
        percent,
    }
}

#[test]
fn five_hour_limit_is_shown_wherever_the_provider_lists_it() {
    let windows = [window("7d Limit", 40.0), window("5h Window", 10.0)];
    assert_eq!(headline(&windows), Some("5h"));
}

#[test]
fn first_limit_is_shown_without_a_five_hour_limit() {
    let windows = [window("Monthly Limit", 10.0), window("Spend Limit", 20.0)];
    assert_eq!(headline(&windows), Some("Monthly"));
    assert_eq!(headline(&[]), None);
}

#[test]
fn five_hour_limit_stays_when_another_limit_is_fuller() {
    let windows = [window("7d Limit", 100.0), window("5h Window", 0.0)];
    assert_eq!(headline(&windows), Some("5h"));
}

#[test]
fn without_a_five_hour_limit_a_fuller_one_takes_over_from_seventy_percent() {
    let limits = |month, week| [window("Monthly Limit", month), window("7d Limit", week)];
    assert_eq!(headline(&limits(10.0, 69.9)), Some("Monthly"));
    assert_eq!(headline(&limits(10.0, 70.0)), Some("7d"));
    assert_eq!(headline(&limits(95.0, 80.0)), Some("Monthly"));
    assert_eq!(headline(&limits(80.0, 80.0)), Some("Monthly"));
}

#[test]
fn summary_adds_the_context_once_it_is_nearly_full() {
    let usage = |used| UsageSnapshot {
        quota_windows: vec![window("5h Window", 62.0)],
        context_used_tokens: Some(used),
        context_window_tokens: Some(100),
        ..UsageSnapshot::default()
    };
    assert_eq!(
        usage_summary(&usage(79)),
        Some((Some(UsageLevel::Normal), String::from("5h 62%")))
    );
    assert_eq!(
        usage_summary(&usage(80)),
        Some((Some(UsageLevel::Normal), String::from("5h 62% · 80% ctx")))
    );
}

#[test]
fn summary_without_limits_falls_back_to_context_tokens_and_plan() {
    let mut usage = UsageSnapshot::default();
    assert_eq!(usage_summary(&usage), None);
    usage.plan_label = Some(String::from("Max"));
    assert_eq!(usage_summary(&usage), Some((None, String::from("Max"))));
    usage.input_tokens = 1_500;
    assert_eq!(
        usage_summary(&usage),
        Some((None, String::from("1.5k tok")))
    );
    usage.context_window_tokens = Some(2_000);
    assert_eq!(
        usage_summary(&usage),
        Some((Some(UsageLevel::Warning), String::from("75% ctx")))
    );
}

#[test]
fn rows_list_every_limit_with_its_reset_and_the_session_values() {
    let usage = UsageSnapshot {
        quota_windows: vec![
            UsageWindow {
                reset_at: Some(String::from("9000")),
                ..window("5h Window", 62.0)
            },
            UsageWindow {
                reset_at: Some(String::from("1000")),
                ..window("7d Limit", 100.0)
            },
            window("Opus 7d Limit", 5.0),
        ],
        input_tokens: 40_000,
        output_tokens: 10_000,
        context_window_tokens: Some(200_000),
        plan_label: Some(String::from("Max")),
        ..UsageSnapshot::default()
    };
    assert_eq!(
        usage_rows(&usage, 1_000),
        vec![
            row("5h", "62% · resets in 2h 13m", Some(62.0)),
            row("7d", "100% · resets now", Some(100.0)),
            row("Opus 7d", "5%", Some(5.0)),
            row("Context", "25%", Some(25.0)),
            row("Tokens", "50.0k (40.0k in, 10.0k out)", None),
            row("Plan", "Max", None),
        ]
    );
}
