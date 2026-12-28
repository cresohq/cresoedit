use std::collections::BTreeSet;

use creso_github::{IssueState, IssueSummary};
use proptest::prelude::*;

use super::{Platform, build_queue, other_platform, parse_dependencies};

fn issue(number: u64, created_at: &str, labels: &[&str], body: &str) -> IssueSummary {
    IssueSummary {
        number,
        title: format!("Issue {number}"),
        body: body.to_owned(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        created_at: created_at.to_owned(),
        url: String::new(),
        state: IssueState::Open,
    }
}

#[test]
fn parses_dependency_lists() {
    assert_eq!(parse_dependencies("Depends on #12"), [12]);
    assert_eq!(
        parse_dependencies("- **Depends on** #3, #4 and #7.\nDepends on #3"),
        [3, 4, 7]
    );
    assert_eq!(
        parse_dependencies("- Depends on #73 (shared `gh` detection)"),
        [73]
    );
    assert_eq!(
        parse_dependencies("depends on the design; see #5"),
        Vec::<u64>::new()
    );
    assert_eq!(parse_dependencies("No deps here #9"), Vec::<u64>::new());
}

#[test]
fn priority_first_then_oldest_then_number() {
    let issues = vec![
        issue(5, "2026-01-03", &[], ""),
        issue(2, "2026-01-01", &[], ""),
        issue(9, "2026-01-05", &["priority"], ""),
        issue(3, "2026-01-01", &[], ""),
    ];
    let order: Vec<u64> = build_queue(issues, &BTreeSet::new(), Some(Platform::MacOs))
        .iter()
        .map(|entry| entry.issue.number)
        .collect();
    assert_eq!(order, [9, 2, 3, 5]);
}

#[test]
fn only_open_dependencies_block() {
    let issues = vec![
        issue(4, "2026-01-01", &[], "Depends on #1, #2"),
        issue(6, "2026-01-02", &[], "Depends on #6"),
    ];
    let open = BTreeSet::from([2, 4, 6]);
    let queue = build_queue(issues, &open, Some(Platform::MacOs));
    assert_eq!(queue.first().map(|e| e.waiting_on.clone()), Some(vec![2]));
    // A self-reference never blocks.
    assert!(queue.get(1).is_some_and(super::QueueEntry::is_ready));
}

/// Every host against no label, one label, and every mix: an issue starts only where all of its
/// labels name the host.
#[test]
fn every_host_starts_only_issues_all_of_whose_platforms_it_is() {
    for host in Platform::ALL {
        for mask in 0..1_usize << Platform::ALL.len() {
            let needs: Vec<Platform> = Platform::ALL
                .into_iter()
                .enumerate()
                .filter(|(bit, _)| mask & (1 << bit) != 0)
                .map(|(_, platform)| platform)
                .collect();
            let labels: Vec<&str> = needs.iter().map(|platform| platform.label()).collect();
            let queue = build_queue(
                vec![issue(1, "", &labels, "")],
                &BTreeSet::new(),
                Some(host),
            );
            let ready = queue.first().is_some_and(super::QueueEntry::is_ready);
            assert_eq!(
                ready,
                needs.iter().all(|platform| *platform == host),
                "{labels:?} on {host:?}"
            );
        }
    }
}

#[test]
fn platform_labels_decide_which_host_runs_an_issue() {
    use Platform::{Linux, MacOs, Windows};
    /// Case, labels of the issue, and the platform it needs on each host.
    type Case = (
        &'static str,
        &'static [&'static str],
        &'static [(Option<Platform>, Option<Platform>)],
    );
    let cases: [Case; 6] = [
        (
            "runs anywhere without a platform label",
            &["agent:ready", "platform:unknown"],
            &[(Some(MacOs), None), (Some(Linux), None), (None, None)],
        ),
        (
            "Linux only",
            &["platform:linux"],
            &[(Some(Linux), None), (Some(MacOs), Some(Linux))],
        ),
        (
            "macOS only",
            &["platform:macos"],
            &[(Some(Linux), Some(MacOs)), (None, Some(MacOs))],
        ),
        // Labels match case-insensitively, like every other label.
        ("another case", &["Platform:macOS"], &[(Some(MacOs), None)]),
        (
            "Windows only",
            &["Platform:Windows"],
            &[
                (None, Some(Windows)),
                (Some(MacOs), Some(Windows)),
                (Some(Linux), Some(Windows)),
            ],
        ),
        (
            "two labels are left to the other platform",
            &["platform:linux", "platform:macos"],
            &[(Some(MacOs), Some(Linux)), (Some(Linux), Some(MacOs))],
        ),
    ];
    for (case, labels, hosts) in cases {
        let labeled = issue(1, "", labels, "");
        for (host, needs) in hosts {
            assert_eq!(other_platform(&labeled, *host), *needs, "{case}: {host:?}");
        }
    }
}

#[test]
fn a_windows_host_runs_only_pure_windows_issues() {
    let queue = build_queue(
        vec![
            issue(1, "", &["Platform:Windows"], ""),
            issue(2, "", &["platform:windows", "platform:linux"], ""),
        ],
        &BTreeSet::new(),
        Some(Platform::Windows),
    );
    assert!(queue.iter().any(|e| e.issue.number == 1 && e.is_ready()));
    assert!(queue.iter().any(|e| e.issue.number == 2 && !e.is_ready()));
    assert_eq!(Platform::Windows.needs_label(), "Needs Windows");
    #[cfg(windows)]
    assert_eq!(Platform::current(), Some(Platform::Windows));
}

#[test]
fn other_platform_issues_stay_queued_but_not_ready() {
    let issues = vec![
        issue(1, "2026-01-01", &["platform:linux"], ""),
        issue(2, "2026-01-02", &["platform:macos"], ""),
    ];
    let queue = build_queue(issues, &BTreeSet::new(), Some(Platform::MacOs));
    let state: Vec<(u64, Option<Platform>, bool)> = queue
        .iter()
        .map(|e| (e.issue.number, e.needs, e.is_ready()))
        .collect();
    assert_eq!(state, [(1, Some(Platform::Linux), false), (2, None, true)]);
    assert_eq!(Platform::Linux.needs_label(), "Needs Linux");
    assert_eq!(Platform::MacOs.needs_label(), "Needs macOS");
}

proptest! {
    #[test]
    fn queue_keeps_every_issue_and_priority_prefix(
        specs in proptest::collection::vec((1u64..500, 0u8..30, any::<bool>()), 0..20)
    ) {
        let issues: Vec<IssueSummary> = specs
            .iter()
            .map(|(number, day, priority)| {
                let labels: &[&str] = if *priority { &["priority"] } else { &[] };
                issue(*number, &format!("2026-01-{day:02}"), labels, "")
            })
            .collect();
        let queue = build_queue(issues, &BTreeSet::new(), Some(Platform::MacOs));
        prop_assert_eq!(queue.len(), specs.len());
        let first_plain = queue
            .iter()
            .position(|e| !e.issue.has_label("priority"))
            .unwrap_or(queue.len());
        prop_assert!(queue.iter().skip(first_plain).all(|e| !e.issue.has_label("priority")));
    }

    #[test]
    fn parse_dependencies_never_panics(body in ".{0,200}") {
        let _ = parse_dependencies(&body);
    }
}
