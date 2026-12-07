use proptest::prelude::*;

use super::{ArchiveOp, MAX_ARCHIVED, apply_archive_op, can_restore, waiting_on_user};
use crate::{IssueResult, ResultKind};

fn result(issue: u64, kind: ResultKind, finished_at: u64) -> IssueResult {
    IssueResult {
        issue,
        title: format!("Issue {issue}"),
        kind,
        url: None,
        detail: String::new(),
        provider: None,
        finished_at,
        chat_id: None,
    }
}

fn issues(list: &[IssueResult]) -> Vec<u64> {
    list.iter().map(|r| r.issue).collect()
}

#[test]
fn archive_one_moves_only_that_result() {
    let mut results = vec![
        result(1, ResultKind::Merged, 10),
        result(2, ResultKind::Failed, 20),
        result(3, ResultKind::Merged, 30),
    ];
    let mut archive = vec![result(9, ResultKind::Merged, 25)];
    let op = ArchiveOp::Archive(vec![result(2, ResultKind::Failed, 20)]);
    assert!(apply_archive_op(&op, &mut results, &mut archive, 50));
    assert_eq!(issues(&results), vec![1, 3]);
    // Sorted by finish time, oldest first.
    assert_eq!(issues(&archive), vec![2, 9]);
    // The same result again: nothing left to move.
    assert!(!apply_archive_op(&op, &mut results, &mut archive, 50));
}

#[test]
fn archive_all_empties_the_list() {
    let mut results = vec![
        result(1, ResultKind::Merged, 10),
        result(2, ResultKind::Blocked, 20),
        result(1, ResultKind::Failed, 5),
    ];
    let mut archive = Vec::new();
    let op = ArchiveOp::Archive(results.clone());
    assert!(apply_archive_op(&op, &mut results, &mut archive, 50));
    assert_eq!(results.len(), 0);
    assert_eq!(
        archive.iter().map(|r| r.finished_at).collect::<Vec<_>>(),
        vec![5, 10, 20]
    );
}

#[test]
fn archive_all_keeps_results_that_arrived_after_the_click() {
    let shown = vec![result(1, ResultKind::Merged, 10)];
    let mut results = shown.clone();
    results.push(result(2, ResultKind::Merged, 20));
    let mut archive = Vec::new();
    apply_archive_op(&ArchiveOp::Archive(shown), &mut results, &mut archive, 50);
    assert_eq!(issues(&results), vec![2]);
    assert_eq!(issues(&archive), vec![1]);
}

#[test]
fn restore_puts_the_result_back_in_finish_order() {
    let mut results = vec![
        result(1, ResultKind::Merged, 10),
        result(3, ResultKind::Merged, 30),
    ];
    let mut archive = vec![
        result(2, ResultKind::Failed, 20),
        result(4, ResultKind::Merged, 40),
    ];
    let op = ArchiveOp::Restore(result(2, ResultKind::Failed, 20));
    assert!(apply_archive_op(&op, &mut results, &mut archive, 50));
    assert_eq!(issues(&results), vec![1, 2, 3]);
    assert_eq!(issues(&archive), vec![4]);
    assert!(!apply_archive_op(&op, &mut results, &mut archive, 50));
}

#[test]
fn restore_into_a_full_list_archives_the_oldest_instead_of_dropping_it() {
    let mut results = vec![
        result(1, ResultKind::Merged, 10),
        result(3, ResultKind::Merged, 30),
    ];
    let mut archive = vec![result(2, ResultKind::Merged, 20)];
    let op = ArchiveOp::Restore(result(2, ResultKind::Merged, 20));
    assert!(apply_archive_op(&op, &mut results, &mut archive, 2));
    assert_eq!(issues(&results), vec![2, 3]);
    assert_eq!(issues(&archive), vec![1]);
}

#[test]
fn a_result_older_than_a_full_list_is_not_restored() {
    let mut results = vec![
        result(2, ResultKind::Merged, 20),
        result(3, ResultKind::Merged, 30),
    ];
    let old = result(1, ResultKind::Failed, 10);
    let mut archive = vec![old.clone()];
    assert!(!can_restore(&old, &results, 2));
    assert!(can_restore(&old, &results, 3));
    let op = ArchiveOp::Restore(old);
    assert!(!apply_archive_op(&op, &mut results, &mut archive, 2));
    assert_eq!(issues(&results), vec![2, 3]);
    assert_eq!(issues(&archive), vec![1]);
}

#[test]
fn archive_is_capped_dropping_the_oldest() {
    let mut results: Vec<IssueResult> = (0..(MAX_ARCHIVED as u64 + 7))
        .map(|n| result(n, ResultKind::Merged, n))
        .collect();
    let mut archive = Vec::new();
    let op = ArchiveOp::Archive(results.clone());
    assert!(apply_archive_op(&op, &mut results, &mut archive, 50));
    assert_eq!(archive.len(), MAX_ARCHIVED);
    assert_eq!(archive.first().map(|r| r.issue), Some(7));
    assert_eq!(
        archive.last().map(|r| r.issue),
        Some(MAX_ARCHIVED as u64 + 6)
    );
}

#[test]
fn only_the_newest_open_result_per_issue_waits_on_the_user() {
    let results = [
        result(1, ResultKind::Failed, 1),
        result(1, ResultKind::Merged, 2),
        result(2, ResultKind::Blocked, 3),
        result(3, ResultKind::PrOpen, 4),
        result(4, ResultKind::Merged, 5),
        result(5, ResultKind::Failed, 6),
    ];
    assert_eq!(
        waiting_on_user(&results)
            .iter()
            .map(|r| r.issue)
            .collect::<Vec<_>>(),
        vec![5, 3, 2]
    );
    assert_eq!(waiting_on_user(&results[..2]).len(), 0);
}

fn kind() -> impl Strategy<Value = ResultKind> {
    prop_oneof![
        Just(ResultKind::Merged),
        Just(ResultKind::PrOpen),
        Just(ResultKind::Blocked),
        Just(ResultKind::Failed),
    ]
}

proptest! {
    /// Archiving then restoring never loses or duplicates a result while under the caps, and
    /// both lists stay in finish order.
    #[test]
    fn archive_and_restore_keep_every_result(
        entries in proptest::collection::vec((0u64..6, kind(), 0u64..20), 0..30),
        picks in proptest::collection::vec(any::<prop::sample::Index>(), 0..10),
    ) {
        let mut results: Vec<IssueResult> =
            entries.iter().map(|(issue, kind, at)| result(*issue, *kind, *at)).collect();
        results.sort_by_key(|r| r.finished_at);
        let mut all = results.clone();
        let mut archive: Vec<IssueResult> = Vec::new();
        for (step, pick) in picks.iter().enumerate() {
            let op = if step % 2 == 0 {
                match results.get(pick.index(results.len().max(1))) {
                    Some(item) => ArchiveOp::Archive(vec![item.clone()]),
                    None => continue,
                }
            } else {
                match archive.get(pick.index(archive.len().max(1))) {
                    Some(item) => ArchiveOp::Restore(item.clone()),
                    None => continue,
                }
            };
            prop_assert!(apply_archive_op(&op, &mut results, &mut archive, 50));
            prop_assert!(results.windows(2).all(|w| w.first().map(|r| r.finished_at) <= w.get(1).map(|r| r.finished_at)));
            prop_assert!(archive.windows(2).all(|w| w.first().map(|r| r.finished_at) <= w.get(1).map(|r| r.finished_at)));
        }
        let mut together: Vec<IssueResult> = results.into_iter().chain(archive).collect();
        let key = |r: &IssueResult| (r.finished_at, r.issue, r.kind.label());
        together.sort_by_key(key);
        all.sort_by_key(key);
        prop_assert_eq!(together, all);
    }
}
