use std::ffi::OsString;

use super::*;

fn absolute() -> OsString {
    std::env::temp_dir()
        .join("creso-rehearsal")
        .into_os_string()
}

fn vars(profile: Option<OsString>, feed: &str) -> Vars {
    Vars {
        profile,
        feed: Some(feed.into()),
        key: Some(" RWQkey \n".into()),
        sandbox: Some(absolute()),
    }
}

#[test]
fn nothing_counts_without_an_absolute_isolated_profile() {
    let feed = "http://127.0.0.1:8080/latest";
    assert_eq!(Rehearsal::parse(vars(None, feed)), Rehearsal::default());
    assert_eq!(
        Rehearsal::parse(vars(Some("relative".into()), feed)),
        Rehearsal::default()
    );
}

#[test]
fn an_isolated_profile_takes_the_feed_key_and_sandbox() {
    let rehearsal = Rehearsal::parse(vars(Some(absolute()), "http://127.0.0.1:8080/latest"));
    assert_eq!(
        rehearsal.feed.as_deref(),
        Some("http://127.0.0.1:8080/latest")
    );
    assert_eq!(rehearsal.key.as_deref(), Some("RWQkey"));
    assert_eq!(rehearsal.sandbox, Some(PathBuf::from(absolute())));
}

#[test]
fn only_a_loopback_http_feed_is_taken() {
    for feed in [
        "http://localhost:1/x",
        "http://[::1]:65535/latest",
        "http://127.0.0.1:9",
    ] {
        assert!(is_loopback(feed), "{feed}");
    }
    for feed in [
        "https://127.0.0.1:8080/x",
        "http://127.0.0.1.example.com:80/x",
        "http://127.0.0.1@example.com:80/x",
        "http://example.com:80/x",
        "http://127.0.0.1/x",
        "http://127.0.0.1:port/x",
        "",
    ] {
        assert!(!is_loopback(feed), "{feed}");
    }
    let rehearsal = Rehearsal::parse(vars(Some(absolute()), "https://api.github.com/x"));
    assert_eq!(rehearsal.feed, None);
}

#[test]
fn a_relative_sandbox_or_empty_key_is_ignored() {
    let rehearsal = Rehearsal::parse(Vars {
        profile: Some(absolute()),
        feed: None,
        key: Some("   ".into()),
        sandbox: Some("sandbox".into()),
    });
    assert_eq!(rehearsal, Rehearsal::default());
}

#[test]
fn release_builds_and_other_systems_have_no_rehearsal() {
    if !cfg!(all(windows, debug_assertions)) {
        assert_eq!(current(), Rehearsal::default());
    }
}
