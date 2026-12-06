//! Which failed issues can be retried.

use std::collections::BTreeSet;

use crate::{IssueResult, ResultKind};

/// Issues whose newest result is a failure, newest first.
///
/// An issue that failed and later ended differently (retried and merged, blocked, …) is not
/// listed again.
pub fn retryable_failures(results: &[IssueResult]) -> Vec<&IssueResult> {
    let mut seen = BTreeSet::new();
    results
        .iter()
        .rev()
        .filter(|result| seen.insert(result.issue))
        .filter(|result| result.kind == ResultKind::Failed)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::retryable_failures;
    use crate::{IssueResult, ResultKind};

    fn result(issue: u64, kind: ResultKind) -> IssueResult {
        IssueResult {
            issue,
            title: String::new(),
            kind,
            url: None,
            detail: String::new(),
            provider: None,
            finished_at: 0,
            chat_id: None,
        }
    }

    #[test]
    fn only_the_newest_result_per_issue_counts() {
        let results = [
            result(1, ResultKind::Failed),
            result(2, ResultKind::Failed),
            result(1, ResultKind::PrOpen),
            result(3, ResultKind::Blocked),
            result(4, ResultKind::Merged),
            result(4, ResultKind::Failed),
            result(2, ResultKind::Failed),
        ];
        let issues: Vec<u64> = retryable_failures(&results)
            .iter()
            .map(|r| r.issue)
            .collect();
        assert_eq!(issues, vec![2, 4]);
        assert_eq!(retryable_failures(&[]).len(), 0);
    }
}
