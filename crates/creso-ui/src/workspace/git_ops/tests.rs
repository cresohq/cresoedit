use super::{
    GIT_FETCH_REFRESH_FOCUSED, GIT_FETCH_REFRESH_VISIBLE, GIT_FULL_FETCH_REFRESH,
    GIT_STATUS_REFRESH_FOCUSED, GIT_STATUS_REFRESH_VISIBLE, git_auto_refresh_policy,
};

#[test]
fn full_fetch_refresh_is_much_slower_than_upstream_fetch() {
    assert!(GIT_FULL_FETCH_REFRESH > GIT_FETCH_REFRESH_FOCUSED);
    assert!(GIT_FULL_FETCH_REFRESH >= std::time::Duration::from_mins(5));
}

#[test]
fn auto_refresh_policy_prefers_fastest_cadence_when_git_is_focused() {
    assert_eq!(
        git_auto_refresh_policy(true, true, true)
            .map(|policy| { (policy.status_interval, policy.fetch_interval) }),
        Some((GIT_STATUS_REFRESH_FOCUSED, Some(GIT_FETCH_REFRESH_FOCUSED)))
    );
}

#[test]
fn auto_refresh_policy_skips_fetch_without_upstream() {
    assert_eq!(
        git_auto_refresh_policy(true, false, false)
            .map(|policy| { (policy.status_interval, policy.fetch_interval) }),
        Some((GIT_STATUS_REFRESH_VISIBLE, None))
    );
}

#[test]
fn auto_refresh_policy_is_disabled_when_git_tab_is_hidden() {
    assert_eq!(git_auto_refresh_policy(false, true, true), None);
    assert_eq!(
        git_auto_refresh_policy(true, false, true).map(|policy| policy.fetch_interval),
        Some(Some(GIT_FETCH_REFRESH_VISIBLE))
    );
}
