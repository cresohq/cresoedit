//! Queue order and `Depends on #N` parsing.

use std::collections::BTreeSet;

use creso_github::IssueSummary;

use crate::PRIORITY_LABEL;

/// One issue in the queue with the open issues it still waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntry {
    /// The issue.
    pub issue: IssueSummary,
    /// Dependencies that are still open.
    pub waiting_on: Vec<u64>,
}

impl QueueEntry {
    /// `true` when all dependencies are closed.
    pub const fn is_ready(&self) -> bool {
        self.waiting_on.is_empty()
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

/// Orders issues `priority` first, then oldest first, and marks open dependencies.
pub fn build_queue(issues: Vec<IssueSummary>, open_issues: &BTreeSet<u64>) -> Vec<QueueEntry> {
    let mut entries: Vec<QueueEntry> = issues
        .into_iter()
        .map(|issue| {
            let waiting_on = parse_dependencies(&issue.body)
                .into_iter()
                .filter(|dep| *dep != issue.number && open_issues.contains(dep))
                .collect();
            QueueEntry { issue, waiting_on }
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
