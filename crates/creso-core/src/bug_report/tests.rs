use super::*;

#[test]
fn exports_known_events_without_log_fields() {
    let event = "2026-12-02T10:20:30.123Z  WARN creso_agents::protocol::jsonrpc: Unrecognized JSON-RPC frame payload=secret-token";
    assert_eq!(
        app_event(event).as_deref(),
        Some("2026-12-02T10:20:30.123Z WARN Agents — Unrecognized JSON-RPC frame")
    );
    assert_eq!(
        app_event("2026-12-02T10:20:30Z ERROR creso_ui::unknown: /Users/private/project")
            .as_deref(),
        Some("2026-12-02T10:20:30Z ERROR UI")
    );
    assert_eq!(
        app_event("secret-token ERROR creso_ui: Atomic save failed"),
        None
    );
    assert_eq!(
        app_event("2026-12-02T10:20:30Z DEBUG creso_ui: Atomic save failed"),
        None
    );
}

#[test]
fn bounds_summary_and_includes_crash_only_on_request() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let older = "2026-12-01T10:20:30Z WARN creso_git: Previous day\n";
    let newer = "2026-12-02T10:20:30Z WARN creso_ui: New day\n";
    fs::write(tmp.path().join("cresoedit.log.2026-12-01"), older)?;
    fs::write(
        tmp.path().join("cresoedit.log.2026-12-02"),
        newer.repeat(MAX_EVENTS - 1),
    )?;
    fs::write(tmp.path().join("cresoedit.log.backup"), newer)?;
    let crash = tmp.path().join("last-crash.log");
    fs::write(
        &crash,
        "=== CresoEdit crash @ unix=123 ===\nlocation=crates/creso-app/src/main.rs:22:13\nsecret payload",
    )?;

    let log_summary = diagnostics_in(tmp.path(), None).unwrap_or_default();
    assert!(log_summary.contains("2026-12-01T10:20:30Z WARN Git"));
    assert_eq!(log_summary.matches(" WARN ").count(), MAX_EVENTS);
    assert!(!log_summary.contains("panic"));

    fs::write(
        tmp.path().join("cresoedit.log.2026-12-02"),
        newer.repeat(MAX_EVENTS + 1),
    )?;
    let crash_report = diagnostics_in(tmp.path(), Some(&crash)).unwrap_or_default();
    assert!(
        crash_report
            .contains("CresoEdit panic (Unix time 123), source `creso-app/src/main.rs:22:13`")
    );
    assert!(!crash_report.contains("secret payload"));
    assert!(!crash_report.contains(" WARN Git"));
    assert_eq!(crash_report.matches(" WARN ").count(), MAX_EVENTS);
    Ok(())
}

#[test]
fn crash_summary_omits_absolute_or_unrecognized_paths() {
    let header = "=== CresoEdit crash @ unix=123 ===";
    for location in [
        "/Users/name/.cargo/registry/src/dependency/lib.rs:22:13",
        "crates/creso-app/src/../../private.rs:22:13",
    ] {
        let log = format!("{header}\nlocation={location}\nprivate panic message");
        assert_eq!(
            crash_summary(&log).as_deref(),
            Some("CresoEdit panic (Unix time 123)")
        );
    }
}

#[test]
fn log_tail_discards_partial_lines() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("log");
    fs::write(&file, "first line\nlog line\n")?;
    assert_eq!(read_log(&file, 9, true)?, "log line\n");
    assert_eq!(read_log(&file, 11, true)?, "log line\n");
    assert_eq!(read_log(&file, 7, true)?, "");
    assert_eq!(read_log(&file, 5, false)?, "first");
    Ok(())
}

#[test]
fn maps_every_workspace_crate_to_an_area() {
    for (target, area) in [
        ("cresoedit", "App"),
        ("creso_core::config", "App"),
        ("creso_github::gh", "GitHub"),
        ("creso_history::store", "History"),
        ("creso_pilot::queue", "Pilot"),
        ("creso_remote::server", "Remote"),
        ("creso_update::install", "Updates"),
    ] {
        let line = format!("2026-12-02T10:20:30Z ERROR {target}: private details");
        assert_eq!(
            app_event(&line),
            Some(format!("2026-12-02T10:20:30Z ERROR {area}")),
            "{target}"
        );
    }
}

#[test]
fn exports_remote_companion_start_and_stop_without_details() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let log = "\
2026-12-02T10:20:30.100Z  INFO creso_remote::server: CresoEdit remote companion server started local_addr=192.168.1.23:8742 access_url=https://secret-host.example/pair?token=secret-token
2026-12-02T10:20:31.000Z  INFO creso_ui::workspace: Opened /Users/private/project
2026-12-02T10:20:32.000Z  INFO creso_remote::server: Paired device secret-device
2026-12-02T10:20:33.000Z  INFO creso_ui: CresoEdit remote companion server started local_addr=10.0.0.1:1
2026-12-02T10:20:34.000Z  INFO creso_remote::server: CresoEdit remote companion server startedish secret
2026-12-02T10:20:35.000Z ERROR creso_remote::server: Remote failure secret-token
2026-12-02T10:20:36.200Z  INFO creso_remote::server: CresoEdit remote companion server stopped extra=secret-trailer
";
    fs::write(tmp.path().join("cresoedit.log.2026-12-02"), log)?;

    let summary = diagnostics_in(tmp.path(), None).unwrap_or_default();
    let events: Vec<_> = summary
        .lines()
        .filter(|line| line.starts_with("2026-"))
        .collect();
    assert_eq!(
        events,
        [
            "2026-12-02T10:20:30.100Z INFO Remote",
            "2026-12-02T10:20:35.000Z ERROR Remote",
            "2026-12-02T10:20:36.200Z INFO Remote",
        ]
    );
    for private in [
        "remote companion",
        "192.168",
        "secret",
        "access_url",
        "local_addr",
        "/Users",
    ] {
        assert!(!summary.contains(private), "{private}");
    }
    Ok(())
}
