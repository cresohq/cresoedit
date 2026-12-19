//! Why the Pilot stopped (or waits) right after Play.
//!
//! Pure: the UI hands in the queue load result and the settings, and shows the returned reason
//! in the Pilot panel (and in the desktop notification when those are on).

use std::fmt;

use creso_github::GhError;

use crate::fallback::{FailureKind, ProviderAvailability};
use crate::queue::{Platform, QueueEntry};
use crate::settings::PilotSettings;

/// Most waiting issues named in one notice; the rest are counted.
const MAX_WAITING_SHOWN: usize = 5;

/// Why loading the queue (or checking the base branch before an issue) failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueLoadFailure {
    /// `gh` is missing or not signed in (seen before calling it).
    GhNotReady,
    /// `gh` reported that no account is signed in.
    NotSignedIn,
    /// `gh` found no GitHub repository for the project; `gh`'s message.
    RepoNotFound(String),
    /// Any other `gh` failure; the error text.
    Gh(String),
    /// The base branch cannot be fetched; the full message.
    BaseBranch(String),
}

impl QueueLoadFailure {
    /// Sorts a `gh` error into a failure the user can act on.
    pub fn from_gh_error(err: &GhError) -> Self {
        match err {
            GhError::NotInstalled => Self::GhNotReady,
            GhError::NotSignedIn => Self::NotSignedIn,
            GhError::Command { message, .. } if looks_like_missing_repo(message) => {
                Self::RepoNotFound(message.clone())
            }
            other => Self::Gh(other.to_string()),
        }
    }
}

/// `gh` prints these when the folder has no GitHub repository it can use.
fn looks_like_missing_repo(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "could not resolve to a repository",
        "repository not found",
        "no git remotes found",
        "none of the git remotes",
        "not a git repository",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

/// An issue that is held back by open dependencies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingIssue {
    /// The issue.
    pub issue: u64,
    /// Open issues it waits on.
    pub on: Vec<u64>,
}

/// An issue labeled for another platform than this machine's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtherPlatformIssue {
    /// The issue.
    pub issue: u64,
    /// The platform it needs.
    pub needs: Platform,
}

/// Why a provider could not be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderBlock {
    /// Turned off in Settings → Providers.
    Disabled,
    /// The CLI is not installed.
    NotInstalled,
    /// Starting or running it failed.
    Failed(FailureKind),
}

impl ProviderBlock {
    /// Short label, e.g. "CLI not installed".
    pub const fn label(self) -> &'static str {
        match self {
            Self::Disabled => "turned off in Settings → Providers",
            Self::NotInstalled => "CLI not installed",
            Self::Failed(kind) => kind.label(),
        }
    }
}

/// Why the Pilot stopped or waits right after Play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// No open issue carries the pickup label.
    NoIssues {
        /// Pickup label in use.
        label: String,
        /// `owner/name`, when known.
        repo: Option<String>,
    },
    /// Every labeled issue waits on `Depends on #N` or is for another platform.
    AllWaiting {
        /// Pickup label in use.
        label: String,
        /// `owner/name`, when known.
        repo: Option<String>,
        /// The issues held back by open dependencies, in queue order.
        waiting: Vec<WaitingIssue>,
        /// The issues labeled for another platform, in queue order.
        other_platform: Vec<OtherPlatformIssue>,
    },
    /// The queue could not be loaded.
    Failed(QueueLoadFailure),
    /// No provider can run the issue; the Pilot retries on its own.
    NoProvider(Vec<(String, ProviderBlock)>),
}

/// Why Play found nothing to start, or `None` when an issue is ready.
pub fn queue_stop_reason(
    load: Result<&[QueueEntry], &QueueLoadFailure>,
    repo: Option<&str>,
    settings: &PilotSettings,
) -> Option<StopReason> {
    let queue = match load {
        Ok(queue) => queue,
        Err(failure) => return Some(StopReason::Failed(failure.clone())),
    };
    if queue.iter().any(QueueEntry::is_ready) {
        return None;
    }
    let label = settings.pickup_label().to_owned();
    let repo = repo.map(ToOwned::to_owned);
    if queue.is_empty() {
        return Some(StopReason::NoIssues { label, repo });
    }
    let waiting = queue
        .iter()
        .filter(|entry| entry.needs.is_none())
        .map(|entry| WaitingIssue {
            issue: entry.issue.number,
            on: entry.waiting_on.clone(),
        })
        .collect();
    let other_platform = queue
        .iter()
        .filter_map(|entry| {
            entry.needs.map(|needs| OtherPlatformIssue {
                issue: entry.issue.number,
                needs,
            })
        })
        .collect();
    Some(StopReason::AllWaiting {
        label,
        repo,
        waiting,
        other_platform,
    })
}

/// The providers that cannot run right now and why, in provider order.
///
/// `blocks` holds the reason recorded for each provider this round (parallel to
/// `availability`); a provider without one that is not available counts as "not available".
/// The same provider with the same reason (two profiles of one CLI) is listed once.
pub fn unavailable_providers(
    names: &[&str],
    availability: &[ProviderAvailability],
    blocks: &[Option<ProviderBlock>],
    now: u64,
) -> Vec<(String, ProviderBlock)> {
    let mut out: Vec<(String, ProviderBlock)> = Vec::new();
    for (index, (name, state)) in names.iter().zip(availability).enumerate() {
        let recorded = blocks.get(index).copied().flatten();
        let block = match state {
            ProviderAvailability::Available => continue,
            ProviderAvailability::LimitedUntil(until) if *until <= now => continue,
            ProviderAvailability::LimitedUntil(_) => {
                recorded.unwrap_or(ProviderBlock::Failed(FailureKind::UsageLimit))
            }
            ProviderAvailability::Unavailable => {
                recorded.unwrap_or(ProviderBlock::Failed(FailureKind::Unavailable))
            }
        };
        let item = ((*name).to_owned(), block);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

fn in_repo(repo: Option<&str>) -> String {
    repo.map_or_else(String::new, |repo| format!(" in {repo}"))
}

fn issue_refs(numbers: &[u64]) -> String {
    numbers
        .iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Names the first [`MAX_WAITING_SHOWN`] items and counts the rest.
fn shortened_list(items: impl ExactSizeIterator<Item = String>) -> String {
    let count = items.len();
    let mut parts: Vec<String> = items.take(MAX_WAITING_SHOWN).collect();
    if count > MAX_WAITING_SHOWN {
        parts.push(format!("{} more", count - MAX_WAITING_SHOWN));
    }
    parts.join("; ")
}

fn waiting_message(
    label: &str,
    repo: Option<&str>,
    waiting: &[WaitingIssue],
    other_platform: &[OtherPlatformIssue],
) -> String {
    let waits = (!waiting.is_empty()).then(|| {
        let verb = if waiting.len() == 1 { "waits" } else { "wait" };
        let list = shortened_list(
            waiting
                .iter()
                .map(|w| format!("#{} waits on {}", w.issue, issue_refs(&w.on))),
        );
        (
            waiting.len(),
            format!("still {verb} on open issues ({list})"),
        )
    });
    let others = (!other_platform.is_empty()).then(|| {
        let verb = if other_platform.len() == 1 {
            "is"
        } else {
            "are"
        };
        let list = shortened_list(
            other_platform
                .iter()
                .map(|o| format!("#{} needs {}", o.issue, o.needs.display_name())),
        );
        (
            other_platform.len(),
            format!("{verb} for another platform ({list})"),
        )
    });
    let (first, second) = match (waits, others) {
        (Some(first), second) => (first, second),
        (None, Some(first)) => (first, None),
        (None, None) => return String::from("Nothing to start."),
    };
    let (count, text) = first;
    let noun = if count == 1 { "issue" } else { "issues" };
    let rest = second.map_or_else(String::new, |(count, text)| format!(", and {count} {text}"));
    format!(
        "Nothing to start: {count} {noun} labeled {label}{} {text}{rest}.",
        in_repo(repo)
    )
}

impl fmt::Display for QueueLoadFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GhNotReady => f.write_str(
                "The GitHub CLI (gh) is not installed or not signed in. Set it up, then press \
                 Play again.",
            ),
            Self::NotSignedIn => f.write_str(
                "The GitHub CLI (gh) is not signed in. Run gh auth login, then press Play again.",
            ),
            Self::RepoNotFound(detail) => write!(
                f,
                "No GitHub repository found for this project ({detail}). Check its GitHub \
                 remote, then press Play again."
            ),
            Self::Gh(detail) => write!(f, "Could not load the queue: {detail}"),
            Self::BaseBranch(message) => f.write_str(message),
        }
    }
}

impl fmt::Display for StopReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoIssues { label, repo } => {
                write!(
                    f,
                    "No open issues labeled {label}{}.",
                    in_repo(repo.as_deref())
                )
            }
            Self::AllWaiting {
                label,
                repo,
                waiting,
                other_platform,
            } => f.write_str(&waiting_message(
                label,
                repo.as_deref(),
                waiting,
                other_platform,
            )),
            Self::Failed(failure) => failure.fmt(f),
            Self::NoProvider(blocked) if blocked.is_empty() => {
                f.write_str("No provider is available. Creso Pilot retries automatically.")
            }
            Self::NoProvider(blocked) => {
                let list = blocked
                    .iter()
                    .map(|(name, block)| format!("{name} ({})", block.label()))
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    f,
                    "No provider is available: {list}. Creso Pilot retries automatically."
                )
            }
        }
    }
}

#[cfg(test)]
mod tests;
