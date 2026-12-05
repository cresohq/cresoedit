#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "snippet bodies use `${1:x}` syntax, not format strings"
)]
#![expect(
    clippy::single_range_in_vec_init,
    reason = "stops hold lists of byte ranges"
)]

use std::ops::Range;

use proptest::prelude::*;

use super::{SnippetEdit, SnippetSession, StopMove, shrink_edit};
use crate::snippets::{ExpandOptions, IndentUnit, expand_body};

const OPTIONS: ExpandOptions<'static> = ExpandOptions {
    base_indent: "",
    indent: IndentUnit::Spaces(4),
};

/// Inserts `body` in place of `doc[replaced]` and returns the new document
/// plus the session (with the insertion edit already applied).
fn insert(
    doc: &str,
    replaced: Range<usize>,
    body: &str,
) -> (String, Vec<Range<usize>>, Option<SnippetSession>) {
    let expanded = expand_body(body, OPTIONS);
    let start = SnippetSession::start(replaced.clone(), &expanded);
    let mut text = doc.to_owned();
    text.replace_range(replaced.clone(), &expanded.text);
    let mut session = start.session;
    if let Some(session) = session.as_mut() {
        assert!(session.is_pending());
        assert!(session.apply_edit(SnippetEdit {
            start: replaced.start,
            old_end: replaced.end,
            new_end: replaced.start + expanded.text.len(),
        }));
        assert!(!session.is_pending());
    }
    (text, start.selections, session)
}

/// Replaces `range` in `text` and reports the edit to the session.
fn edit(text: &mut String, session: &mut SnippetSession, range: Range<usize>, new: &str) -> bool {
    text.replace_range(range.clone(), new);
    session.apply_edit(SnippetEdit {
        start: range.start,
        old_end: range.end,
        new_end: range.start + new.len(),
    })
}

fn slices(text: &str, ranges: &[Range<usize>]) -> Vec<String> {
    ranges
        .iter()
        .map(|range| text.get(range.clone()).unwrap_or("<bad>").to_owned())
        .collect()
}

#[test]
fn starts_at_first_placeholder_with_default_selected() {
    let (text, selections, session) = insert("x fo y", 2..4, "for ${1:item} in ${2:iter} {$0}");
    assert_eq!(text, "x for item in iter {} y");
    assert_eq!(slices(&text, &selections), ["item"]);
    let session = session.as_ref();
    assert_eq!(session.map(SnippetSession::bounds), Some(2..21));
    assert_eq!(session.map(SnippetSession::current_index), Some(0));
}

#[test]
fn snippet_without_placeholders_places_caret_and_has_no_session() {
    let (text, selections, session) = insert("ab", 0..2, "hello()");
    assert_eq!(text, "hello()");
    assert_eq!(selections, [7..7]);
    assert!(session.is_none());
    let (text, selections, session) = insert("ab", 0..2, "f($0)");
    assert_eq!(text, "f()");
    assert_eq!(selections, [2..2]);
    assert!(session.is_none());
}

#[test]
fn typing_replaces_placeholder_and_shifts_later_stops() -> Result<(), String> {
    let (mut text, _, session) = insert("", 0..0, "for ${1:item} in ${2:iter} {$0}");
    let mut session = session.ok_or("no session")?;
    assert!(edit(&mut text, &mut session, 4..8, "x"));
    assert!(edit(&mut text, &mut session, 5..5, "yz"));
    assert_eq!(slices(&text, session.current_ranges()), ["xyz"]);
    assert_eq!(session.next_stop(), StopMove::Select(vec![11..15]));
    assert_eq!(text.get(11..15), Some("iter"));
    // `$0` sits right after the last placeholder's `{`.
    match session.next_stop() {
        StopMove::Finish(ranges) => assert_eq!(ranges, [17..17]),
        StopMove::Select(ranges) => return Err(format!("expected finish, got {ranges:?}")),
    }
    assert_eq!(text.get(16..18), Some("{}"));
    Ok(())
}

#[test]
fn previous_moves_back_and_stays_on_first_stop() -> Result<(), String> {
    let (_, _, session) = insert("", 0..0, "${1:a} ${2:b} ${3:c}");
    let mut session = session.ok_or("no session")?;
    assert_eq!(session.next_stop(), StopMove::Select(vec![2..3]));
    assert_eq!(session.next_stop(), StopMove::Select(vec![4..5]));
    assert_eq!(session.previous_stop(), StopMove::Select(vec![2..3]));
    assert_eq!(session.previous_stop(), StopMove::Select(vec![0..1]));
    assert_eq!(session.previous_stop(), StopMove::Select(vec![0..1]));
    Ok(())
}

#[test]
fn mirrored_stops_grow_together() -> Result<(), String> {
    let (mut text, selections, session) = insert("", 0..0, "<${1:div}>$0</${1}>");
    let mut session = session.ok_or("no session")?;
    assert_eq!(text, "<div></div>");
    assert_eq!(selections, [1..4, 7..10]);
    // Multi-cursor edits arrive in descending order, each in pre-edit coordinates.
    assert!(edit(&mut text, &mut session, 7..10, "p"));
    assert!(edit(&mut text, &mut session, 1..4, "p"));
    assert!(edit(&mut text, &mut session, 6..6, "re"));
    assert!(edit(&mut text, &mut session, 2..2, "re"));
    assert_eq!(text, "<pre></pre>");
    assert_eq!(slices(&text, session.current_ranges()), ["pre", "pre"]);
    assert_eq!(session.next_stop(), StopMove::Finish(vec![5..5]));
    Ok(())
}

#[test]
fn empty_placeholder_takes_typed_text() -> Result<(), String> {
    let (mut text, selections, session) = insert("", 0..0, "f($1, $2)");
    let mut session = session.ok_or("no session")?;
    assert_eq!(selections, [2..2]);
    assert!(edit(&mut text, &mut session, 2..2, "a"));
    assert!(edit(&mut text, &mut session, 3..3, "b"));
    assert_eq!(slices(&text, session.current_ranges()), ["ab"]);
    assert_eq!(session.next_stop(), StopMove::Select(vec![6..6]));
    assert!(edit(&mut text, &mut session, 6..6, "c"));
    assert_eq!(text, "f(ab, c)");
    // Implicit `$0` at the end moved behind the typed text.
    assert_eq!(session.next_stop(), StopMove::Finish(vec![8..8]));
    Ok(())
}

#[test]
fn edits_before_the_snippet_shift_everything_and_edits_after_do_not() -> Result<(), String> {
    let (mut text, _, session) = insert("let  = 1;", 4..4, "${1:a}-${2:b}");
    let mut session = session.ok_or("no session")?;
    assert_eq!(text, "let a-b = 1;");
    assert!(edit(&mut text, &mut session, 0..0, "//"));
    assert_eq!(session.bounds(), 6..9);
    assert!(edit(&mut text, &mut session, 12..13, ""));
    assert_eq!(session.bounds(), 6..9);
    assert_eq!(slices(&text, session.current_ranges()), ["a"]);
    Ok(())
}

#[test]
fn edits_crossing_the_bounds_end_the_session() -> Result<(), String> {
    let (mut text, _, session) = insert("xx", 1..1, "${1:a}$2");
    let mut first = session.clone().ok_or("no session")?;
    assert!(!edit(&mut text.clone(), &mut first, 0..2, ""));
    let mut second = session.ok_or("no session")?;
    assert!(!edit(&mut text, &mut second, 1..3, "q"));
    Ok(())
}

#[test]
fn unexpected_first_edit_ends_a_pending_session() -> Result<(), String> {
    let expanded = expand_body("${1:a}$2", OPTIONS);
    let mut session = SnippetSession::start(0..0, &expanded)
        .session
        .ok_or("no session")?;
    assert!(session.contains(&(99..99)));
    assert!(!session.apply_edit(SnippetEdit {
        start: 0,
        old_end: 0,
        new_end: 5,
    }));
    Ok(())
}

#[test]
fn selection_outside_bounds_is_detected() -> Result<(), String> {
    let (_, _, session) = insert("ab cd", 3..3, "${1:x}y");
    let session = session.ok_or("no session")?;
    assert!(session.contains(&(3..4)));
    assert!(session.contains(&(5..5)));
    assert!(session.contains(&(3..3)));
    assert!(!session.contains(&(2..2)));
    assert!(!session.contains(&(6..6)));
    Ok(())
}

#[test]
fn nested_placeholder_collapses_when_parent_is_replaced() -> Result<(), String> {
    let (mut text, selections, session) = insert("", 0..0, "${1:a ${2:b}} $0");
    let mut session = session.ok_or("no session")?;
    assert_eq!(slices(&text, &selections), ["a b"]);
    assert!(edit(&mut text, &mut session, 0..3, "z"));
    assert_eq!(text, "z ");
    let StopMove::Select(ranges) = session.next_stop() else {
        return Err("expected stop 2".into());
    };
    assert!(
        ranges
            .iter()
            .all(|range| range.start <= range.end && range.end <= text.len())
    );
    Ok(())
}

#[test]
fn shrink_edit_finds_the_changed_part() {
    let edit = |start, old_end, new_end| SnippetEdit {
        start,
        old_end,
        new_end,
    };
    assert_eq!(shrink_edit("fn name()", "fn namé()"), edit(6, 7, 8));
    assert_eq!(shrink_edit("aaa", "aaaa"), edit(3, 3, 4));
    assert_eq!(shrink_edit("abc", "abc"), edit(3, 3, 3));
    assert_eq!(shrink_edit("x你y", "x好y"), edit(1, 4, 4));
    assert_eq!(shrink_edit("", "ab"), edit(0, 0, 2));
}

#[test]
fn whole_document_ime_commit_keeps_the_session() -> Result<(), String> {
    let (mut text, _, session) = insert("", 0..0, "fn ${1:name}($2)");
    let mut session = session.ok_or("no session")?;
    let before = text.clone();
    text.replace_range(3..7, "名前");
    assert!(session.apply_edit(shrink_edit(&before, &text)));
    assert_eq!(slices(&text, session.current_ranges()), ["名前"]);
    Ok(())
}

proptest! {
    #[test]
    fn shrink_edit_reproduces_the_change(before in "[ab你]{0,8}", after in "[ab你]{0,8}") {
        let edit = shrink_edit(&before, &after);
        let mut rebuilt = before.clone();
        let inserted = after.get(edit.start..edit.new_end).unwrap_or("<bad>");
        prop_assert!(edit.start <= edit.old_end && edit.old_end <= before.len());
        rebuilt.replace_range(edit.start..edit.old_end, inserted);
        prop_assert_eq!(rebuilt, after);
    }


    #[test]
    fn ranges_stay_ordered_and_inside_text(
        edits in prop::collection::vec((0usize..40, 0usize..6, "[a-c]{0,3}"), 0..20),
        tabs in 0usize..4,
    ) {
        let (mut text, _, session) = insert("0123456789", 3..5, "a ${1:bb} ${2:c$3} $1 d");
        let Some(mut session) = session else {
            return Err(TestCaseError::fail("no session"));
        };
        for _ in 0..tabs {
            let _ = session.next_stop();
        }
        for (start, len, insert) in edits {
            let start = start.min(text.len());
            let end = (start + len).min(text.len());
            if !edit(&mut text, &mut session, start..end, &insert) {
                break;
            }
            let bounds = session.bounds();
            prop_assert!(bounds.start <= bounds.end && bounds.end <= text.len());
            for ranges in &session.stops {
                for range in ranges {
                    prop_assert!(range.start <= range.end);
                    prop_assert!(bounds.start <= range.start && range.end <= bounds.end);
                }
            }
        }
    }
}
