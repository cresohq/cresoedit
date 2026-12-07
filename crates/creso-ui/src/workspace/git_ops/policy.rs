//! How often the background loop refreshes Git status and fetches remotes.

use std::time::Duration;

pub(super) const GIT_AUTO_REFRESH_TICK: Duration = Duration::from_secs(2);
const GIT_STATUS_REFRESH_FOCUSED: Duration = Duration::from_secs(2);
pub(super) const GIT_STATUS_REFRESH_VISIBLE: Duration = Duration::from_secs(8);
const GIT_FETCH_REFRESH_FOCUSED: Duration = Duration::from_secs(20);
const GIT_FETCH_REFRESH_VISIBLE: Duration = Duration::from_secs(60);
/// Upstream fetch while the Git tab is hidden, so the status bar Sync button still shows
/// incoming/outgoing commits.
pub(super) const GIT_HIDDEN_REFRESH: Duration = Duration::from_mins(5);
/// Infrequent `fetch --all` so the branch picker can show ahead/behind for non-current branches
/// without the previous every-20s full-remote hammering.
pub(super) const GIT_FULL_FETCH_REFRESH: Duration = Duration::from_mins(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GitAutoRefreshPolicy {
    pub(super) status_interval: Duration,
    pub(super) fetch_interval: Option<Duration>,
    /// Whether the periodic `fetch --all` for the branch picker runs.
    pub(super) full_fetch: bool,
}

/// Picks the refresh cadence. With the Git tab hidden only a cheap upstream fetch runs every few
/// minutes (and nothing at all without an upstream).
pub(super) fn git_auto_refresh_policy(
    git_visible: bool,
    git_focused: bool,
    has_upstream: bool,
) -> Option<GitAutoRefreshPolicy> {
    if !git_visible {
        return has_upstream.then_some(GitAutoRefreshPolicy {
            status_interval: GIT_HIDDEN_REFRESH,
            fetch_interval: Some(GIT_HIDDEN_REFRESH),
            full_fetch: false,
        });
    }
    let (status_interval, fetch_interval) = if git_focused {
        (GIT_STATUS_REFRESH_FOCUSED, GIT_FETCH_REFRESH_FOCUSED)
    } else {
        (GIT_STATUS_REFRESH_VISIBLE, GIT_FETCH_REFRESH_VISIBLE)
    };
    Some(GitAutoRefreshPolicy {
        status_interval,
        fetch_interval: has_upstream.then_some(fetch_interval),
        full_fetch: true,
    })
}

#[cfg(test)]
mod tests;
