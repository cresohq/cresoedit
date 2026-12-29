//! What needs no process. The exchanges with a real one are tested in the CresoEdit repository
//! next to the app's own host (`crates/creso-extensions/tests/editor_hosts.rs`).

use super::{TestEditors, TestError, apply, validate_transaction};
use crate::editors::{Replacement, Transaction};

fn transaction(edits: &[(std::ops::Range<usize>, &str)]) -> Transaction {
    let edits = edits
        .iter()
        .map(|(range, text)| Replacement::new(range.clone(), *text))
        .collect();
    Transaction::new(3, edits)
}

#[test]
fn edits_apply_to_the_text_they_were_proposed_for() -> Result<(), TestError> {
    let mut text = String::from("a€b");
    let proposed = transaction(&[(0..1, "x"), (1..4, ""), (5..5, "!")]);
    let sent = apply(&proposed, 3, &mut text)?;
    assert_eq!(text, "xb!");
    // In the order the extension applies them, each to the result of the one before.
    let mut mirror = String::from("a€b");
    for edit in sent {
        mirror.replace_range(edit.range, &edit.text);
    }
    assert_eq!(mirror, text);
    Ok(())
}

#[test]
fn invalid_transactions_change_nothing() {
    let reversed = std::ops::Range { start: 4, end: 1 };
    for (revision, edits) in [
        (4, vec![(0..1, "x")]),
        (3, vec![]),
        (3, vec![(0..1, "x"), (0..1, "y")]),
        (3, vec![(1..4, "x"), (0..1, "y")]),
        (3, vec![(2..4, "splits a character")]),
        (3, vec![(5..6, "past the end")]),
        (3, vec![(reversed, "x")]),
    ] {
        let proposed = transaction(&edits);
        let mut text = String::from("a€b");
        assert!(
            validate_transaction(&proposed, revision, &text).is_err(),
            "{edits:?}"
        );
        assert!(apply(&proposed, revision, &mut text).is_err());
        assert_eq!(text, "a€b");
    }
}

#[test]
fn a_missing_program_is_an_error() {
    let editors = TestEditors::new("/no/such/extension");
    let opened = editors.open("grid", "a.txt");
    assert!(matches!(opened, Err(TestError::Io(_))), "{opened:?}");
    assert!(editors.session().is_none());
}
