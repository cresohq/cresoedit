use std::time::{Duration, Instant};

use super::{REFRESH_INTERVAL, StarTracker, StarsDisplay};
use crate::fetch::StarsFailure;
use crate::remote::GithubRepo;

fn repo(owner: &str, name: &str) -> GithubRepo {
    GithubRepo {
        owner: owner.to_owned(),
        name: name.to_owned(),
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
        let mut tracker = StarTracker::default();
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
    let mut tracker = StarTracker::default();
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
