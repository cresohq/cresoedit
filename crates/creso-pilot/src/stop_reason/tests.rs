use creso_github::{GhError, IssueState, IssueSummary};

use super::{
    OtherPlatformIssue, ProviderBlock, QueueLoadFailure, StopReason, WaitingIssue,
    queue_stop_reason, unavailable_providers,
};
use crate::fallback::{FailureKind, ProviderAvailability};
use crate::queue::{Platform, QueueEntry};
use crate::settings::PilotSettings;

fn entry(number: u64, waiting_on: &[u64]) -> QueueEntry {
    QueueEntry {
        issue: IssueSummary {
            number,
            title: format!("Issue {number}"),
            body: String::new(),
            labels: Vec::new(),
            created_at: String::new(),
            url: String::new(),
            state: IssueState::Open,
        },
        waiting_on: waiting_on.to_vec(),
        needs: None,
    }
}

fn other_platform_entry(number: u64, needs: Platform) -> QueueEntry {
    QueueEntry {
        needs: Some(needs),
        ..entry(number, &[])
    }
}

fn settings_with_label(label: &str) -> PilotSettings {
    PilotSettings {
        pickup_label: label.to_owned(),
        ..PilotSettings::default()
    }
}

#[test]
fn a_ready_issue_means_no_stop() {
    let queue = [entry(1, &[2]), entry(3, &[])];
    let reason = queue_stop_reason(Ok(&queue), Some("o/r"), &PilotSettings::default());
    assert_eq!(reason, None);
}

#[test]
fn empty_queue_names_label_and_repo() {
    let reason = queue_stop_reason(
        Ok(&[]),
        Some("cresohq/cresoedit"),
        &PilotSettings::default(),
    );
    assert_eq!(
        reason,
        Some(StopReason::NoIssues {
            label: String::from("agent:ready"),
            repo: Some(String::from("cresohq/cresoedit")),
        })
    );
    assert_eq!(
        reason.map(|r| r.to_string()).as_deref(),
        Some("No open issues labeled agent:ready in cresohq/cresoedit.")
    );
}

#[test]
fn empty_queue_uses_the_custom_label_and_works_without_repo() {
    let reason = queue_stop_reason(Ok(&[]), None, &settings_with_label("  bot  "));
    assert_eq!(
        reason.map(|r| r.to_string()).as_deref(),
        Some("No open issues labeled bot.")
    );
}

#[test]
fn blank_label_falls_back_to_the_default() {
    let reason = queue_stop_reason(Ok(&[]), None, &settings_with_label("   "));
    assert!(matches!(reason, Some(StopReason::NoIssues { label, .. }) if label == "agent:ready"));
}

#[test]
fn all_waiting_lists_the_dependencies() {
    let queue = [entry(5, &[3]), entry(7, &[3, 4])];
    let reason = queue_stop_reason(Ok(&queue), Some("o/r"), &PilotSettings::default());
    assert_eq!(
        reason,
        Some(StopReason::AllWaiting {
            label: String::from("agent:ready"),
            repo: Some(String::from("o/r")),
            waiting: vec![
                WaitingIssue {
                    issue: 5,
                    on: vec![3]
                },
                WaitingIssue {
                    issue: 7,
                    on: vec![3, 4]
                },
            ],
            other_platform: Vec::new(),
        })
    );
    assert_eq!(
        reason.map(|r| r.to_string()).as_deref(),
        Some(
            "Nothing to start: 2 issues labeled agent:ready in o/r still wait on open issues \
             (#5 waits on #3; #7 waits on #3, #4)."
        )
    );
}

#[test]
fn only_other_platform_issues_name_the_platform() {
    let queue = [
        other_platform_entry(97, Platform::Linux),
        other_platform_entry(98, Platform::Linux),
    ];
    let reason = queue_stop_reason(Ok(&queue), Some("o/r"), &PilotSettings::default());
    assert_eq!(
        reason,
        Some(StopReason::AllWaiting {
            label: String::from("agent:ready"),
            repo: Some(String::from("o/r")),
            waiting: Vec::new(),
            other_platform: vec![
                OtherPlatformIssue {
                    issue: 97,
                    needs: Platform::Linux
                },
                OtherPlatformIssue {
                    issue: 98,
                    needs: Platform::Linux
                },
            ],
        })
    );
    assert_eq!(
        reason.map(|r| r.to_string()).as_deref(),
        Some(
            "Nothing to start: 2 issues labeled agent:ready in o/r are for another platform \
             (#97 needs Linux; #98 needs Linux)."
        )
    );
}

#[test]
fn waiting_and_other_platform_issues_are_both_named() {
    // An issue for another platform that also waits counts as another platform's issue.
    let mut both = other_platform_entry(9, Platform::MacOs);
    both.waiting_on = vec![3];
    let queue = [entry(5, &[3]), both];
    let text = queue_stop_reason(Ok(&queue), None, &PilotSettings::default())
        .map_or_default(|r| r.to_string());
    assert_eq!(
        text,
        "Nothing to start: 1 issue labeled agent:ready still waits on open issues (#5 waits on \
         #3), and 1 is for another platform (#9 needs macOS)."
    );
}

#[test]
fn a_ready_issue_beside_other_platform_issues_starts() {
    let queue = [other_platform_entry(9, Platform::Linux), entry(5, &[])];
    assert_eq!(
        queue_stop_reason(Ok(&queue), None, &PilotSettings::default()),
        None
    );
}

#[test]
fn single_waiting_issue_is_singular() {
    let queue = [entry(5, &[3])];
    let text = queue_stop_reason(Ok(&queue), None, &PilotSettings::default())
        .map_or_default(|r| r.to_string());
    assert!(
        text.contains("1 issue labeled agent:ready still waits on open issues"),
        "{text}"
    );
}

#[test]
fn long_waiting_lists_are_shortened() {
    let queue: Vec<QueueEntry> = (10..18).map(|n| entry(n, &[1])).collect();
    let text = queue_stop_reason(Ok(&queue), None, &PilotSettings::default())
        .map_or_default(|r| r.to_string());
    assert!(text.contains("#14 waits on #1; 3 more)"), "{text}");
    assert!(!text.contains("#15"), "{text}");
}

#[test]
fn load_failures_are_passed_through() {
    let failure = QueueLoadFailure::NotSignedIn;
    let reason = queue_stop_reason(Err(&failure), None, &PilotSettings::default());
    assert_eq!(
        reason,
        Some(StopReason::Failed(QueueLoadFailure::NotSignedIn))
    );
    assert!(
        reason
            .map_or_default(|r| r.to_string())
            .contains("gh auth login")
    );
}

fn command_error(message: &str) -> GhError {
    GhError::Command {
        command: String::from("issue list"),
        message: message.to_owned(),
    }
}

#[test]
fn gh_errors_are_classified() {
    assert_eq!(
        QueueLoadFailure::from_gh_error(&GhError::NotInstalled),
        QueueLoadFailure::GhNotReady
    );
    assert_eq!(
        QueueLoadFailure::from_gh_error(&GhError::NotSignedIn),
        QueueLoadFailure::NotSignedIn
    );
    for message in [
        "GraphQL: Could not resolve to a Repository with the name 'a/b'. (repository)",
        "no git remotes found",
        "none of the git remotes configured for this repository point to a known GitHub host",
        "fatal: not a git repository (or any of the parent directories): .git",
    ] {
        assert_eq!(
            QueueLoadFailure::from_gh_error(&command_error(message)),
            QueueLoadFailure::RepoNotFound(message.to_owned()),
            "{message}"
        );
    }
    assert_eq!(
        QueueLoadFailure::from_gh_error(&command_error("HTTP 502")),
        QueueLoadFailure::Gh(String::from("gh issue list failed: HTTP 502"))
    );
}

#[test]
fn failure_messages_say_what_to_do() {
    let repo = QueueLoadFailure::RepoNotFound(String::from("no git remotes found")).to_string();
    assert!(repo.starts_with("No GitHub repository found for this project (no git remotes found)"));
    let base = QueueLoadFailure::BaseBranch(String::from("The base branch dev is not on origin."));
    assert_eq!(base.to_string(), "The base branch dev is not on origin.");
    let other = QueueLoadFailure::Gh(String::from("boom")).to_string();
    assert_eq!(other, "Could not load the queue: boom");
    assert!(
        QueueLoadFailure::GhNotReady
            .to_string()
            .contains("GitHub CLI")
    );
}

#[test]
fn unavailable_providers_use_recorded_reasons() {
    let names = ["Claude Code", "Codex", "Gemini", "OpenCode"];
    let availability = [
        ProviderAvailability::Unavailable,
        ProviderAvailability::LimitedUntil(200),
        ProviderAvailability::Unavailable,
        ProviderAvailability::Available,
    ];
    let blocks = [
        Some(ProviderBlock::NotInstalled),
        None,
        None,
        Some(ProviderBlock::Disabled),
    ];
    assert_eq!(
        unavailable_providers(&names, &availability, &blocks, 100),
        vec![
            (String::from("Claude Code"), ProviderBlock::NotInstalled),
            (
                String::from("Codex"),
                ProviderBlock::Failed(FailureKind::UsageLimit)
            ),
            (
                String::from("Gemini"),
                ProviderBlock::Failed(FailureKind::Unavailable)
            ),
        ]
    );
}

#[test]
fn the_same_provider_and_reason_is_listed_once() {
    let names = ["Codex", "Codex", "Codex"];
    let availability = [ProviderAvailability::Unavailable; 3];
    let blocks = [
        Some(ProviderBlock::NotInstalled),
        Some(ProviderBlock::NotInstalled),
        Some(ProviderBlock::Failed(FailureKind::NotSignedIn)),
    ];
    assert_eq!(
        unavailable_providers(&names, &availability, &blocks, 0),
        vec![
            (String::from("Codex"), ProviderBlock::NotInstalled),
            (
                String::from("Codex"),
                ProviderBlock::Failed(FailureKind::NotSignedIn)
            ),
        ]
    );
}

#[test]
fn passed_limits_do_not_block() {
    let names = ["Codex"];
    let availability = [ProviderAvailability::LimitedUntil(50)];
    assert_eq!(
        unavailable_providers(&names, &availability, &[], 100),
        Vec::new()
    );
}

#[test]
fn no_provider_message_lists_each_provider() {
    let reason = StopReason::NoProvider(vec![
        (String::from("Claude Code"), ProviderBlock::NotInstalled),
        (
            String::from("Codex"),
            ProviderBlock::Failed(FailureKind::UsageLimit),
        ),
    ]);
    assert_eq!(
        reason.to_string(),
        "No provider is available: Claude Code (CLI not installed), Codex (usage limit \
         reached). Creso Pilot retries automatically."
    );
    assert_eq!(
        StopReason::NoProvider(Vec::new()).to_string(),
        "No provider is available. Creso Pilot retries automatically."
    );
}
