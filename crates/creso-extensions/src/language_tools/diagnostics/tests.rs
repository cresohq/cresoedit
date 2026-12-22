use creso_extension_api::editors::Replacement;
use creso_extension_api::language::{Fix, Severity};
use proptest::prelude::*;

use super::*;

fn problem(range: Range<usize>) -> Diagnostic {
    Diagnostic {
        range,
        severity: Severity::Warning,
        message: "Trailing whitespace".into(),
        code: None,
        fixes: vec![Fix {
            title: "Remove".into(),
            edits: vec![Replacement {
                range: 5..7,
                text: String::new(),
            }],
        }],
    }
}

fn only(range: Range<usize>) -> Vec<Range<usize>> {
    std::iter::once(range).collect()
}

fn ranges(store: &DocumentDiagnostics) -> Vec<Range<usize>> {
    store
        .items()
        .iter()
        .map(|item| item.range.clone())
        .collect()
}

#[test]
fn reports_for_older_revisions_are_dropped() {
    let mut store = DocumentDiagnostics::new(1);
    assert!(store.accept(1, Report::new(vec![problem(5..7)])));
    store.edit(&(0..0), 1);
    store.advance(2);
    // The answer to revision 1 arrives after the edit: dropped, the moved problem stays.
    assert!(!store.accept(1, Report::new(Vec::new())));
    assert_eq!(ranges(&store), only(6..8));
    // A report that keeps the problems changes nothing.
    assert!(!store.accept(2, Report::default()));
    assert!(store.accept(2, Report::new(Vec::new())));
    assert_eq!(store.items().len(), 0);
}

#[test]
fn late_reports_move_along_with_the_edits_since() {
    let mut store = DocumentDiagnostics::new(1);
    store.edit(&(0..0), 3);
    store.advance(2);
    store.edit(&(0..1), 0);
    store.advance(3);
    // Made for the text before both edits, then for the one between them.
    assert!(store.accept_late(1, Report::new(vec![problem(5..7)])));
    assert_eq!(ranges(&store), only(7..9));
    assert!(!store.fixes_apply());
    assert!(store.accept_late(2, Report::new(vec![problem(5..7)])));
    assert_eq!(ranges(&store), only(4..6));
    // Older than what is shown, from the future, or without problems.
    assert!(!store.accept_late(1, Report::new(Vec::new())));
    assert!(!store.accept_late(4, Report::new(Vec::new())));
    assert!(!store.accept_late(2, Report::default()));
    assert!(store.accept_late(3, Report::new(vec![problem(5..7)])));
    assert!(store.fixes_apply());
}

#[test]
fn late_reports_need_every_edit_since() {
    let mut store = DocumentDiagnostics::new(1);
    for revision in 2..=(MAX_MOVES as u64 + 2) {
        store.edit(&(0..0), 1);
        store.advance(revision);
    }
    assert!(!store.accept_late(1, Report::new(vec![problem(5..7)])));
    assert!(store.accept_late(2, Report::new(vec![problem(5..7)])));
    assert_eq!(ranges(&store), only(5 + MAX_MOVES..7 + MAX_MOVES));
}

#[test]
fn edits_move_grow_shrink_and_remove_problems() {
    let mut store = DocumentDiagnostics::new(1);
    store.accept(
        1,
        Report::new(vec![problem(2..4), problem(6..9), problem(12..12)]),
    );
    // Typing before a problem moves it; typing inside grows it; at its end it stays.
    store.edit(&(0..0), 2);
    assert_eq!(ranges(&store), [4..6, 8..11, 14..14]);
    store.edit(&(9..9), 1);
    assert_eq!(ranges(&store), [4..6, 8..12, 15..15]);
    store.edit(&(12..12), 3);
    assert_eq!(ranges(&store), [4..6, 8..12, 18..18]);
    // Deleting the whole text of a problem removes it; an empty problem only moves.
    store.edit(&(3..7), 0);
    assert_eq!(ranges(&store), [4..8, 14..14]);
    store.edit(&(2..9), 0);
    assert_eq!(ranges(&store), only(7..7));
}

#[test]
fn fixes_apply_only_at_the_reported_revision() {
    let text = Rope::from("let x = 1;  \n");
    let mut store = DocumentDiagnostics::new(4);
    store.accept(4, Report::new(vec![problem(10..12)]));
    assert_eq!(
        store.fix_edits(1, 0, 0, &text),
        Ok(vec![(5..7, String::new())])
    );
    assert!(store.fix_edits(1, 0, 1, &text).is_err());
    assert!(store.fix_edits(1, 1, 0, &text).is_err());
    store.edit(&(0..0), 1);
    store.advance(5);
    assert_eq!(
        store.fix_edits(1, 0, 0, &text),
        Err("The text changed after the extension suggested this fix.")
    );
}

#[test]
fn fixes_offered_from_an_earlier_report_do_not_apply() {
    let text = Rope::from("let x = 1;  \n");
    let mut store = DocumentDiagnostics::new(4);
    store.accept(4, Report::new(vec![problem(10..12)]));
    let offered = store.serial();
    // A second report for the same revision, for example after a save, replaces the list.
    store.accept(4, Report::new(vec![problem(10..12)]));
    assert!(store.fix_edits(offered, 0, 0, &text).is_err());
    assert!(store.fix_edits(store.serial(), 0, 0, &text).is_ok());
}

#[test]
fn queries_find_problems_at_offsets_and_in_ranges() {
    let mut store = DocumentDiagnostics::new(0);
    store.accept(0, Report::new(vec![problem(2..4), problem(8..8)]));
    let at = |offset| store.at(offset).map(|(index, _)| index).collect::<Vec<_>>();
    assert_eq!(at(1), Vec::<usize>::new());
    assert_eq!(at(2), [0]);
    assert_eq!(at(3), [0]);
    assert_eq!(at(4), Vec::<usize>::new());
    assert_eq!(at(8), [1]);
    assert_eq!(store.within(0..3).count(), 1);
    assert_eq!(store.within(4..9).count(), 1);
    assert_eq!(store.within(5..8).count(), 0);
}

#[test]
fn reports_must_not_split_characters() {
    let text = Rope::from("a€b");
    let mut whole = problem(1..4);
    whole.fixes.clear();
    assert!(check_report(&Report::new(vec![whole.clone()]), &text).is_ok());
    // The fix deletes bytes 5..7, past the end of this text.
    assert!(check_report(&Report::new(vec![problem(1..4)]), &text).is_err());
    whole.range = 1..2;
    assert!(check_report(&Report::new(vec![whole]), &text).is_err());
    assert!(check_report(&Report::default(), &text).is_ok());
}

proptest! {
    /// Whatever the edits, problems stay inside the text with ordered ends.
    #[test]
    fn shifted_problems_stay_inside_the_text(
        starts in proptest::collection::vec((0usize..60, 0usize..10), 1..8),
        edits in proptest::collection::vec((0usize..80, 0usize..20, 0usize..20), 0..20),
    ) {
        let mut length = 80usize;
        let mut store = DocumentDiagnostics::new(0);
        let items: Vec<_> = starts
            .iter()
            .map(|&(start, len)| problem(start..(start + len).min(length)))
            .collect();
        store.accept(0, Report::new(items));
        for (revision, &(start, removed, inserted)) in (1u64..).zip(&edits) {
            let start = start.min(length);
            let end = (start + removed).min(length);
            store.edit(&(start..end), inserted);
            store.advance(revision);
            length = length - (end - start) + inserted;
            for item in store.items() {
                prop_assert!(item.range.start <= item.range.end);
                prop_assert!(item.range.end <= length);
            }
        }
    }
}
