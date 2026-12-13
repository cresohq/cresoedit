use std::time::{Duration, Instant};

use super::{
    GithubRepo, REFRESH_INTERVAL, StarTracker, StarsDisplay, StarsFailure, parse_remote_url,
    parse_star_count, select_repository,
};
use crate::GhError;

fn repo(owner: &str, name: &str) -> GithubRepo {
    GithubRepo {
        owner: owner.to_owned(),
        name: name.to_owned(),
    }
}

#[test]
fn recognizes_https_and_ssh_remotes() {
    let expected = Some(repo("cresohq", "cresoedit"));
    for url in [
        "https://github.com/cresohq/cresoedit",
        "https://github.com/cresohq/cresoedit.git",
        "https://github.com/cresohq/cresoedit/",
        "http://www.github.com/cresohq/cresoedit.git",
        "https://user:token@github.com/cresohq/cresoedit.git",
        "git@github.com:cresohq/cresoedit.git",
        "git@github.com:cresohq/cresoedit",
        "GitHub.com:cresohq/cresoedit.git",
        "ssh://git@github.com/cresohq/cresoedit.git",
        "ssh://git@github.com:22/cresohq/cresoedit.git",
        "ssh://git@ssh.github.com:443/cresohq/cresoedit.git",
        "git://github.com/cresohq/cresoedit.git",
        "  git@github.com:cresohq/cresoedit.git\n",
    ] {
        assert_eq!(parse_remote_url(url), expected, "{url}");
    }
    assert_eq!(
        parse_remote_url("git@github.com:my-org/my.repo_name.git"),
        Some(repo("my-org", "my.repo_name"))
    );
}

#[test]
fn rejects_other_hosts_and_malformed_remotes() {
    for url in [
        "https://gitlab.com/cresohq/cresoedit.git",
        "git@bitbucket.org:cresohq/cresoedit.git",
        "https://github.com.evil.example/cresohq/cresoedit",
        "https://github.com/cresohq",
        "https://github.com/",
        "git@github.com:cresohq/../x",
        "file:///home/me/github.com/cresohq/cresoedit",
        "/srv/git/github.com:cresohq/cresoedit",
        "../cresoedit",
        "",
    ] {
        assert_eq!(parse_remote_url(url), None, "{url}");
    }
}

#[test]
fn selects_remotes_like_gh() {
    let settings = "remote.origin.url git@github.com:me/fork.git\n\
                    remote.upstream.url https://github.com/cresohq/cresoedit.git\n";
    assert_eq!(
        select_repository(settings),
        Some(repo("cresohq", "cresoedit"))
    );
    let github_over_origin = "remote.origin.url https://github.com/me/a\n\
                              remote.github.url https://github.com/me/b\n";
    assert_eq!(select_repository(github_over_origin), Some(repo("me", "b")));
    // A non-GitHub `upstream` does not count; other names come alphabetically.
    let mixed = "remote.upstream.url https://gitlab.com/x/y\n\
                 remote.zeta.url https://github.com/z/z\n\
                 remote.alpha.url https://github.com/a/a\n";
    assert_eq!(select_repository(mixed), Some(repo("a", "a")));
    assert_eq!(select_repository(""), None);
    assert_eq!(
        select_repository("remote.origin.url https://gitlab.com/x/y\n"),
        None
    );
}

#[test]
fn the_gh_default_repository_wins() {
    let base = "remote.origin.url git@github.com:me/fork.git\n\
                remote.origin.gh-resolved base\n\
                remote.upstream.url https://github.com/cresohq/cresoedit.git\n";
    assert_eq!(select_repository(base), Some(repo("me", "fork")));
    let parent = "remote.origin.url git@github.com:me/fork.git\n\
                  remote.origin.gh-resolved cresohq/cresoedit\n";
    assert_eq!(
        select_repository(parent),
        Some(repo("cresohq", "cresoedit"))
    );
    let dotted = "remote.my.fork.url git@github.com:me/fork.git\n";
    assert_eq!(select_repository(dotted), Some(repo("me", "fork")));
}

#[test]
fn parses_counts_including_zero() {
    assert_eq!(parse_star_count("0\n").ok(), Some(0));
    assert_eq!(parse_star_count("12345").ok(), Some(12345));
    assert!(parse_star_count("").is_err());
    assert!(parse_star_count("null").is_err());
    assert!(parse_star_count("-1").is_err());
}

#[test]
fn classifies_gh_failures() {
    let command = |message: &str| GhError::Command {
        command: String::from("api repos/o/r"),
        message: message.to_owned(),
    };
    let cases = [
        (GhError::NotInstalled, Some(StarsFailure::MissingGh)),
        (GhError::NotSignedIn, Some(StarsFailure::SignedOut)),
        (GhError::Timeout(String::new()), Some(StarsFailure::Offline)),
        (GhError::Cancelled(String::new()), None),
        (
            command("API rate limit exceeded for user ID 1. (HTTP 403)"),
            Some(StarsFailure::RateLimited),
        ),
        (
            command("Bad credentials (HTTP 401)"),
            Some(StarsFailure::SignedOut),
        ),
        (
            command("Not Found (HTTP 404)"),
            Some(StarsFailure::NotFound),
        ),
        (
            command("error connecting to api.github.com"),
            Some(StarsFailure::Offline),
        ),
        (command("something else"), Some(StarsFailure::Other)),
    ];
    for (error, expected) in cases {
        assert_eq!(StarsFailure::classify(&error), expected, "{error}");
    }
}

/// A fake clock and request counter around a tracker.
struct Harness {
    tracker: StarTracker,
    start: Instant,
    now: Instant,
    requests: usize,
}

impl Harness {
    fn new(repo_value: Option<GithubRepo>) -> Self {
        let mut tracker = StarTracker::new();
        tracker.set_repo(repo_value);
        let start = Instant::now();
        Self {
            tracker,
            start,
            now: start,
            requests: 0,
        }
    }

    /// Advances the clock, firing every request that falls due on the way (each one
    /// answered right away with `result`), like the UI timer does.
    fn run_for(&mut self, span: Duration, result: Result<u64, StarsFailure>) {
        let end = self.now + span;
        while let Some(wait) = self.tracker.next_due_in(self.now) {
            if self.now + wait > end {
                break;
            }
            self.now += wait;
            let Some(ticket) = self.tracker.start(self.now) else {
                break;
            };
            self.requests += 1;
            assert!(self.tracker.finish(ticket.id, result, self.now));
        }
        self.now = end;
    }
}

#[test]
fn refreshes_every_interval_while_visible() {
    let mut harness = Harness::new(Some(repo("o", "r")));
    assert_eq!(harness.tracker.display(), Some(StarsDisplay::Loading));
    harness.tracker.set_visible(true);
    harness.run_for(Duration::from_secs(1), Ok(0));
    assert_eq!(harness.requests, 1);
    assert_eq!(
        harness.tracker.display(),
        Some(StarsDisplay::Count {
            stars: 0,
            failure: None
        })
    );
    harness.run_for(REFRESH_INTERVAL * 3, Ok(7));
    assert_eq!(harness.requests, 4);
    assert_eq!(
        harness.tracker.next_due_in(harness.now),
        REFRESH_INTERVAL.checked_sub(Duration::from_secs(1))
    );
}

#[test]
fn never_fetches_while_hidden_and_once_when_shown_again() {
    let mut harness = Harness::new(Some(repo("o", "r")));
    harness.run_for(REFRESH_INTERVAL * 5, Ok(1));
    assert_eq!(harness.requests, 0, "hidden from the start");
    assert_eq!(harness.tracker.next_due_in(harness.now), None);

    harness.tracker.set_visible(true);
    harness.run_for(Duration::from_secs(5), Ok(1));
    assert_eq!(harness.requests, 1);
    harness.tracker.set_visible(false);
    harness.run_for(REFRESH_INTERVAL * 4, Ok(2));
    assert_eq!(harness.requests, 1, "no requests over several intervals");

    harness.tracker.set_visible(true);
    harness.run_for(Duration::from_secs(5), Ok(2));
    assert_eq!(harness.requests, 2, "a single refresh of the stale count");
    assert_eq!(
        harness.tracker.display(),
        Some(StarsDisplay::Count {
            stars: 2,
            failure: None
        })
    );
}

#[test]
fn reuses_a_fresh_count_when_shown_again() {
    let mut harness = Harness::new(Some(repo("o", "r")));
    harness.tracker.set_visible(true);
    harness.run_for(Duration::from_secs(1), Ok(3));
    harness.tracker.set_visible(false);
    harness.run_for(Duration::from_secs(60), Ok(3));
    harness.tracker.set_visible(true);
    harness.run_for(Duration::from_secs(1), Ok(3));
    assert_eq!(harness.requests, 1);
    assert!(harness.tracker.next_due_in(harness.now).is_some());
}

#[test]
fn switching_projects_reuses_their_fresh_counts() {
    let mut harness = Harness::new(Some(repo("o", "a")));
    harness.tracker.set_visible(true);
    harness.run_for(Duration::from_secs(1), Ok(10));
    assert!(harness.tracker.set_repo(Some(repo("o", "b"))));
    assert_eq!(harness.tracker.display(), Some(StarsDisplay::Loading));
    harness.run_for(Duration::from_secs(1), Ok(20));
    assert!(harness.tracker.set_repo(Some(repo("o", "a"))));
    harness.run_for(Duration::from_secs(1), Ok(99));
    assert_eq!(harness.requests, 2);
    assert_eq!(
        harness.tracker.display(),
        Some(StarsDisplay::Count {
            stars: 10,
            failure: None
        })
    );
    assert!(!harness.tracker.set_repo(Some(repo("o", "a"))));
    assert!(harness.tracker.set_repo(None));
    assert_eq!(harness.tracker.display(), None);
    assert_eq!(harness.tracker.next_due_in(harness.now), None);
}

#[test]
fn ignores_replies_after_a_project_or_remote_change() -> Result<(), &'static str> {
    let now = Instant::now();
    let mut tracker = StarTracker::new();
    tracker.set_repo(Some(repo("o", "a")));
    tracker.set_visible(true);
    let ticket = tracker.start(now).ok_or("a request is due")?;
    assert_eq!(ticket.repo, repo("o", "a"));
    assert!(tracker.start(now).is_none(), "requests never overlap");
    tracker.set_repo(Some(repo("o", "b")));
    assert!(!tracker.finish(ticket.id, Ok(5), now));
    assert_eq!(tracker.display(), Some(StarsDisplay::Loading));

    let second = tracker.start(now).ok_or("the new repository is due")?;
    assert!(
        tracker.set_visible(false),
        "hiding drops the running request"
    );
    assert!(!tracker.finish(second.id, Ok(5), now));
    assert!(!tracker.set_visible(false));
    Ok(())
}

#[test]
fn failures_back_off_and_never_show_a_misleading_zero() {
    let mut harness = Harness::new(Some(repo("o", "r")));
    harness.tracker.set_visible(true);
    harness.run_for(Duration::from_secs(1), Err(StarsFailure::Offline));
    assert_eq!(
        harness.tracker.display(),
        Some(StarsDisplay::Unavailable(StarsFailure::Offline))
    );
    // Retries after 1, 2, 4, 8 minutes, then every 10: no tight loop.
    harness.run_for(Duration::from_mins(30), Err(StarsFailure::Offline));
    assert_eq!(harness.requests, 6);

    let mut signed_out = Harness::new(Some(repo("o", "r")));
    signed_out.tracker.set_visible(true);
    let almost_three = REFRESH_INTERVAL
        .saturating_mul(3)
        .saturating_sub(Duration::from_secs(1));
    signed_out.run_for(almost_three, Err(StarsFailure::SignedOut));
    assert_eq!(signed_out.requests, 3, "one attempt per interval");
    // Showing the badge again does not retry before the backoff ends.
    signed_out.tracker.set_visible(false);
    signed_out.tracker.set_visible(true);
    signed_out.run_for(Duration::from_millis(500), Err(StarsFailure::SignedOut));
    assert_eq!(signed_out.requests, 3);
}

#[test]
fn a_failed_refresh_keeps_the_last_count() {
    let mut harness = Harness::new(Some(repo("o", "r")));
    harness.tracker.set_visible(true);
    harness.run_for(Duration::from_secs(1), Ok(42));
    harness.run_for(REFRESH_INTERVAL, Err(StarsFailure::RateLimited));
    assert_eq!(
        harness.tracker.display(),
        Some(StarsDisplay::Count {
            stars: 42,
            failure: Some(StarsFailure::RateLimited)
        })
    );
    harness.run_for(REFRESH_INTERVAL, Ok(43));
    assert_eq!(
        harness.tracker.display(),
        Some(StarsDisplay::Count {
            stars: 43,
            failure: None
        })
    );
    assert!(harness.now > harness.start);
}

#[test]
fn outside_a_github_project_nothing_is_due() {
    let mut harness = Harness::new(None);
    harness.tracker.set_visible(true);
    harness.run_for(REFRESH_INTERVAL * 3, Ok(1));
    assert_eq!(harness.requests, 0);
    assert_eq!(harness.tracker.display(), None);
}
