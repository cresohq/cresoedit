use creso_agents::{AgentProfilesConfig, ApprovalMode, ProviderId, UsageSnapshot, UsageWindow};

use super::{
    HandoffKind, HistoryTracker, build_switch_spec, compact_usage_badge, detect_usage_limit,
    format_usage_summary,
};

#[test]
fn history_handoff_formats_provider_and_account_switches() {
    let mut history = HistoryTracker::default();
    assert_eq!(history.prepare_wire_prompt("hello"), "hello");

    history.record_user("What files exist?");
    history.record_assistant(ProviderId::Antigravity, "Cargo.toml and src/.");
    history.mark_handoff(HandoffKind::Provider);
    let provider_wire = history.prepare_wire_prompt("Now summarize Cargo.toml");
    assert!(provider_wire.contains("What files exist?"));
    assert!(provider_wire.contains("Cargo.toml and src/."));
    assert!(provider_wire.contains("Now summarize Cargo.toml"));
    // Second prompt sends plain text again.
    assert_eq!(history.prepare_wire_prompt("thanks"), "thanks");

    history.mark_handoff(HandoffKind::Account);
    let account_wire = history.prepare_wire_prompt("Continue please");
    assert!(account_wire.contains("account was switched"));
    assert!(account_wire.contains("Continue please"));
}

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
fn a_switch_keeps_the_mode_of_the_chat_and_ignores_the_apps()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bin = dir.path().join(if cfg!(windows) {
        "fake-codex.exe"
    } else {
        "fake-codex"
    });
    std::fs::write(&bin, "#!/bin/sh\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))?;
    }

    let mut profiles = AgentProfilesConfig::default();
    profiles.approval_mode = ApprovalMode::AutoApprove;
    profiles.custom_binaries.insert(ProviderId::Codex, bin);
    for approval in [ApprovalMode::Ask, ApprovalMode::Auto] {
        let codex = ProviderId::Codex;
        let spec = build_switch_spec(&profiles, dir.path(), codex, None, None, approval)?;
        assert_eq!(spec.approval_mode, approval);
    }
    Ok(())
}
