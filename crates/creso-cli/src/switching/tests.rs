use std::time::Duration;

use creso_agents::{ProviderId, UsageSnapshot, UsageWindow};

use super::{chat_entries, compact_usage_badge, detect_usage_limit, format_usage_summary};
use crate::client::ChatEntry;

#[test]
fn usage_limit_detection_and_formatting_work() {
    assert!(detect_usage_limit("Usage limit reached. Try again at 18:00.").is_some());
    assert!(detect_usage_limit("error: 429 rate_limit exceeded").is_some());
    assert!(detect_usage_limit("Everything succeeded.").is_none());

    let snapshot = UsageSnapshot {
        input_tokens: 1200,
        output_tokens: 300,
        context_window_tokens: Some(10_000),
        quota_windows: vec![UsageWindow {
            label: String::from("5h Window"),
            used_percent: 42.0,
            reset_at: Some(String::from("18:00")),
        }],
        ..UsageSnapshot::default()
    };
    let summary = format_usage_summary(&snapshot);
    assert!(summary.contains("tokens: 1500 (15% ctx)"));
    assert!(summary.contains("5h: 42% (resets 18:00)"));
    assert_eq!(compact_usage_badge(&snapshot).as_deref(), Some("5h 42%"));
}

#[test]
fn a_saved_chat_tells_when_it_was_used_and_what_it_does() {
    let entry = |minutes: Option<u64>, is_archived| ChatEntry {
        id: String::from("a"),
        title: String::from("Fix the tests"),
        provider: ProviderId::Codex,
        age: minutes.map(|minutes| Duration::from_secs(minutes * 60 + 5)),
        is_archived,
        is_working: !is_archived,
        is_current: !is_archived,
    };
    for (entry, detail) in [
        (
            entry(Some(0), false),
            "Codex · working · current · just now",
        ),
        (entry(None, false), "Codex · working · current"),
        (entry(Some(1), true), "Codex · archived · 1 minute ago"),
        (entry(Some(180), true), "Codex · archived · 3 hours ago"),
        (entry(Some(3000), true), "Codex · archived · 2 days ago"),
    ] {
        let options = chat_entries(&[entry]);
        let details: Vec<_> = options
            .iter()
            .map(|option| option.detail.as_str())
            .collect();
        assert_eq!(details, [detail]);
    }
}
