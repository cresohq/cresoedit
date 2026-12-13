//! When to read a repository's star count: the refresh schedule, the cache, and stale replies.
//!
//! Pure state with an injected clock (`now` arguments), so tests drive it without waiting.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::fetch::StarsFailure;
use crate::remote::GithubRepo;

/// How long a star count counts as fresh; the badge refreshes this often while it is shown.
pub(crate) const REFRESH_INTERVAL: Duration = Duration::from_mins(10);
/// First retry after a failure that usually passes (offline); doubles up to the interval.
const FIRST_RETRY: Duration = Duration::from_mins(1);
/// Repositories whose last count is kept (for switching back and forth between projects).
const CACHE_LIMIT: usize = 16;

/// What the badge shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarsDisplay {
    /// The first count is still loading.
    Loading,
    /// A count, with the failure of the last refresh when it could not be updated.
    Count {
        /// Stars of the repository.
        stars: u64,
        /// Why the last refresh failed, if it did.
        failure: Option<StarsFailure>,
    },
    /// No count could be loaded yet.
    Unavailable(StarsFailure),
}

/// A started request. Hand its `id` back to [`StarTracker::finish`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FetchTicket {
    /// Identifies this request; replies of older requests are ignored.
    pub(crate) id: u64,
    /// Repository to read.
    pub(crate) repo: GithubRepo,
}

#[derive(Debug, Clone, Copy)]
struct Cached {
    stars: u64,
    fetched_at: Instant,
}

#[derive(Debug, Clone, Copy)]
struct Failure {
    kind: StarsFailure,
    at: Instant,
    attempts: u32,
}

impl Failure {
    fn retry_at(self) -> Instant {
        let delay = if self.kind.is_transient() {
            let factor = 1_u32 << self.attempts.saturating_sub(1).min(8);
            FIRST_RETRY.saturating_mul(factor).min(REFRESH_INTERVAL)
        } else {
            REFRESH_INTERVAL
        };
        self.at + delay
    }
}

/// The star count of the current project's repository.
#[derive(Debug, Default)]
pub(crate) struct StarTracker {
    repo: Option<GithubRepo>,
    visible: bool,
    cache: HashMap<GithubRepo, Cached>,
    /// Failures of the current repository since its last successful read.
    failure: Option<Failure>,
    in_flight: Option<u64>,
    next_id: u64,
}

impl StarTracker {
    /// The current repository, `None` outside a GitHub project.
    pub(crate) const fn repo(&self) -> Option<&GithubRepo> {
        self.repo.as_ref()
    }

    /// Sets the project's repository. A change drops the running request (its reply will be
    /// ignored) and the failures of the old repository; a cached count of the new one is reused.
    /// Returns `true` when the repository changed.
    pub(crate) fn set_repo(&mut self, repo: Option<GithubRepo>) -> bool {
        if self.repo == repo {
            return false;
        }
        self.repo = repo;
        self.failure = None;
        self.in_flight = None;
        true
    }

    /// Shows or hides the badge. Hiding drops the running request.
    /// Returns `true` when a running request was dropped (the caller cancels it).
    pub(crate) const fn set_visible(&mut self, visible: bool) -> bool {
        self.visible = visible;
        !visible && self.in_flight.take().is_some()
    }

    /// When the next request is due, while the badge is shown and nothing runs.
    fn due_at(&self, now: Instant) -> Option<Instant> {
        if !self.visible || self.in_flight.is_some() {
            return None;
        }
        let repo = self.repo.as_ref()?;
        let fresh_until = self
            .cache
            .get(repo)
            .map(|cached| cached.fetched_at + REFRESH_INTERVAL);
        let retry_at = self.failure.map(Failure::retry_at);
        Some(fresh_until.into_iter().chain(retry_at).max().unwrap_or(now))
    }

    /// How long until the next request is due (zero when it is due now). `None` while hidden,
    /// outside a GitHub project, or while a request runs: then no timer is needed.
    pub(crate) fn next_due_in(&self, now: Instant) -> Option<Duration> {
        self.due_at(now)
            .map(|due| due.saturating_duration_since(now))
    }

    /// Starts a request when one is due.
    pub(crate) fn start(&mut self, now: Instant) -> Option<FetchTicket> {
        if self.due_at(now)? > now {
            return None;
        }
        let repo = self.repo.clone()?;
        self.next_id = self.next_id.wrapping_add(1);
        self.in_flight = Some(self.next_id);
        Some(FetchTicket {
            id: self.next_id,
            repo,
        })
    }

    /// Takes the reply of request `id`. Replies of dropped or older requests are ignored.
    /// Returns `true` when the reply was taken.
    pub(crate) fn finish(
        &mut self,
        id: u64,
        result: Result<u64, StarsFailure>,
        now: Instant,
    ) -> bool {
        if self.in_flight != Some(id) {
            return false;
        }
        self.in_flight = None;
        let Some(repo) = self.repo.clone() else {
            return false;
        };
        match result {
            Ok(stars) => {
                self.failure = None;
                self.remember(repo, stars, now);
            }
            Err(kind) => {
                let attempts = self
                    .failure
                    .map_or(1, |failure| failure.attempts.saturating_add(1));
                self.failure = Some(Failure {
                    kind,
                    at: now,
                    attempts,
                });
            }
        }
        true
    }

    /// Keeps a count read at `fetched_at`, dropping the oldest one beyond the cache limit.
    pub(crate) fn remember(&mut self, repo: GithubRepo, stars: u64, fetched_at: Instant) {
        if !self.cache.contains_key(&repo) && self.cache.len() >= CACHE_LIMIT {
            let oldest = self
                .cache
                .iter()
                .min_by_key(|(_, cached)| cached.fetched_at)
                .map(|(repo, _)| repo.clone());
            if let Some(oldest) = oldest {
                self.cache.remove(&oldest);
            }
        }
        self.cache.insert(repo, Cached { stars, fetched_at });
    }

    /// Every cached count with the time it was read.
    pub(crate) fn counts(&self) -> impl Iterator<Item = (&GithubRepo, u64, Instant)> {
        self.cache
            .iter()
            .map(|(repo, cached)| (repo, cached.stars, cached.fetched_at))
    }

    /// What the badge shows for the current repository; `None` outside a GitHub project.
    pub(crate) fn display(&self) -> Option<StarsDisplay> {
        let repo = self.repo.as_ref()?;
        let failure = self.failure.map(|failure| failure.kind);
        Some(match (self.cache.get(repo), failure) {
            (Some(cached), failure) => StarsDisplay::Count {
                stars: cached.stars,
                failure,
            },
            (None, Some(kind)) => StarsDisplay::Unavailable(kind),
            (None, None) => StarsDisplay::Loading,
        })
    }
}

#[cfg(test)]
mod tests;
