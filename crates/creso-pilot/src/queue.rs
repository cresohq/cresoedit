//! Queue order, `Depends on #N` parsing, and `platform:` labels.

use std::collections::BTreeSet;

use creso_github::IssueSummary;

use crate::PRIORITY_LABEL;

/// An operating system an issue can be labeled for (`platform:linux`, `platform:macos`, `platform:windows`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// `platform:linux`.
    Linux,
    /// `platform:macos`.
    MacOs,
    /// `platform:windows`.
    Windows,
}

impl Platform {
    /// Every platform with a label, in label order.
    pub const ALL: [Self; 3] = [Self::Linux, Self::MacOs, Self::Windows];

    /// The platform this build runs on, or `None` on any other operating system.
    pub const fn current() -> Option<Self> {
        if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(windows) {
            Some(Self::Windows)
        } else {
            None
        }
    }

    /// The issue label, e.g. `platform:linux`.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Linux => "platform:linux",
            Self::MacOs => "platform:macos",
            Self::Windows => "platform:windows",
        }
    }

    /// Name shown to the user, e.g. "macOS".
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Linux => "Linux",
            Self::MacOs => "macOS",
            Self::Windows => "Windows",
        }
    }

    /// Short queue badge, e.g. "Needs Linux".
    pub fn needs_label(self) -> String {
        format!("Needs {}", self.display_name())
    }
}

/// The other platform an issue is labeled for, or `None` when `host` can work on it.
///
/// Issues without a `platform:` label run anywhere, and issues labeled only for `host` run on
/// `host`. An issue that also names another platform needs multiple machines, so no
/// single machine starts it: the rule of AGENTS.md §7.1. On an
/// unknown host every `platform:` label is another platform.
pub fn other_platform(issue: &IssueSummary, host: Option<Platform>) -> Option<Platform> {
    Platform::ALL
        .into_iter()
        .find(|platform| Some(*platform) != host && issue.has_label(platform.label()))
}

/// One issue in the queue with the open issues it still waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntry {
    /// The issue.
    pub issue: IssueSummary,
    /// Dependencies that are still open.
    pub waiting_on: Vec<u64>,
    /// The other platform the issue is labeled for; this machine never starts it.
    pub needs: Option<Platform>,
}

impl QueueEntry {
    /// `true` when all dependencies are closed and this machine's platform can work on it.
    pub const fn is_ready(&self) -> bool {
        self.waiting_on.is_empty() && self.needs.is_none()
    }
}

/// Finds every `#N` after `Depends on` (case-insensitive) on the same line.
///
/// Accepts lists such as `Depends on #3, #4 and #7` and Markdown emphasis around the phrase.
pub fn parse_dependencies(body: &str) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    for line in body.lines() {
        let lower = line.to_ascii_lowercase();
        let mut search_from = 0;
        while let Some(found) = lower
            .get(search_from..)
            .and_then(|rest| rest.find("depends on"))
        {
            let start = search_from + found + "depends on".len();
            let tail = line.get(start..).unwrap_or_default();
            for number in issue_refs_until_sentence_end(tail) {
                if !out.contains(&number) {
                    out.push(number);
                }
            }
            search_from = start;
        }
    }
    out
}

/// Reads `#N` references from the start of `text`, stopping at the first word that is not a
/// reference, separator, or `and`.
fn issue_refs_until_sentence_end(text: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let token = token.trim_matches(|c: char| matches!(c, '*' | '_' | ':' | '(' | ')' | '.'));
        if token.is_empty() || token.eq_ignore_ascii_case("and") {
            continue;
        }
        let Some(digits) = token.strip_prefix('#') else {
            break;
        };
        match digits.parse::<u64>() {
            Ok(number) => out.push(number),
            Err(_) => break,
        }
    }
    out
}

/// Orders issues `priority` first, then oldest first, and marks open dependencies and issues
/// labeled for another platform than `host`.
pub fn build_queue(
    issues: Vec<IssueSummary>,
    open_issues: &BTreeSet<u64>,
    host: Option<Platform>,
) -> Vec<QueueEntry> {
    let mut entries: Vec<QueueEntry> = issues
        .into_iter()
        .map(|issue| {
            let waiting_on = parse_dependencies(&issue.body)
                .into_iter()
                .filter(|dep| *dep != issue.number && open_issues.contains(dep))
                .collect();
            let needs = other_platform(&issue, host);
            QueueEntry {
                issue,
                waiting_on,
                needs,
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        let a_priority = a.issue.has_label(PRIORITY_LABEL);
        let b_priority = b.issue.has_label(PRIORITY_LABEL);
        b_priority
            .cmp(&a_priority)
            .then_with(|| a.issue.created_at.cmp(&b.issue.created_at))
            .then_with(|| a.issue.number.cmp(&b.issue.number))
    });
    entries
}

#[cfg(test)]
mod tests;
