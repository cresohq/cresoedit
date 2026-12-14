use creso_core::Rope;
use creso_extension_api::editors::Replacement;
use creso_extension_api::language::assist::MAX_COMPLETION_LINE;
use creso_extension_api::language::{CompletionItem, Completions, Formatted};

use super::{completion_items, cursor_line, formatted_text};

fn edit(range: std::ops::Range<usize>, text: &str) -> Replacement {
    Replacement {
        range,
        text: text.into(),
    }
}

#[test]
fn completion_answers_are_checked_against_the_text() {
    let text = Rope::from("let é = fo");
    let offset = text.len();
    assert_eq!(completion_items(None, offset, &text), Ok(Vec::new()));
    let mut item = CompletionItem::new("foo");
    item.replace = Some(offset - 2..offset);
    let answer = Completions {
        items: vec![item.clone()],
    };
    assert_eq!(
        completion_items(Some(answer), offset, &text),
        Ok(vec![item.clone()])
    );
    // "é" is two bytes: a range starting inside it is rejected.
    item.replace = Some(5..offset);
    let answer = Completions { items: vec![item] };
    assert!(completion_items(Some(answer), offset, &text).is_err());
}

#[test]
fn formatting_applies_edits_or_takes_the_whole_text() {
    let source = "a  =1\nb=2";
    assert_eq!(formatted_text(source, None), Ok(None));
    assert_eq!(
        formatted_text(source, Some(Formatted::text("a = 1\r\nb = 2"))),
        Ok(Some("a = 1\nb = 2".into()))
    );
    let edits = vec![edit(1..3, " "), edit(4..4, " "), edit(7..8, " = ")];
    assert_eq!(
        formatted_text(source, Some(Formatted::edits(edits))),
        Ok(Some("a = 1\nb = 2".into()))
    );
    // The same text again counts as already formatted.
    assert_eq!(
        formatted_text(source, Some(Formatted::text(source))),
        Ok(None)
    );
    assert_eq!(
        formatted_text(source, Some(Formatted::edits(Vec::new()))),
        Ok(None)
    );
}

#[test]
fn formatting_edits_must_stay_on_character_boundaries() {
    let source = "é x";
    let split = Formatted::edits(vec![edit(1..2, "e")]);
    assert!(formatted_text(source, Some(split)).is_err());
    let overlapping = Formatted::edits(vec![edit(0..3, ""), edit(2..3, "")]);
    assert!(formatted_text(source, Some(overlapping)).is_err());
    let outside = Formatted::edits(vec![edit(3..9, "")]);
    assert!(formatted_text(source, Some(outside)).is_err());
}

#[test]
fn the_cursor_line_is_sent_without_its_line_break() {
    let text = Rope::from("first\n  sécond line\nthird");
    let offset = "first\n  séc".len();
    assert_eq!(cursor_line(&text, offset), (6, "  sécond line".into()));
    assert_eq!(cursor_line(&text, text.len()), (21, "third".into()));
    assert_eq!(cursor_line(&text, 0), (0, "first".into()));
    assert_eq!(cursor_line(&Rope::new(), 0), (0, String::new()));
}

#[test]
fn long_lines_are_cut_around_the_cursor() {
    let line = "é".repeat(MAX_COMPLETION_LINE);
    let text = Rope::from(line.as_str());
    let offset = line.len() / 2;
    let (start, sent) = cursor_line(&text, offset);
    assert!(sent.len() <= MAX_COMPLETION_LINE);
    assert!(start <= offset && offset <= start + sent.len());
    assert_eq!(line.get(start..start + sent.len()), Some(sent.as_str()));
}
