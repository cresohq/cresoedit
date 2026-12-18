#![expect(clippy::expect_used, reason = "tests assert that a preview exists")]

use std::path::PathBuf;

use super::*;

fn chip(path: &str, range: Option<(usize, usize)>, snippet: Option<&str>) -> ContextAttachment {
    ContextAttachment {
        label: String::from("label"),
        path: PathBuf::from(path),
        line_range: range,
        snippet: snippet.map(String::from),
        image: None,
        prompt_skill: false,
        inline_range: None,
    }
}

#[test]
fn chips_without_content_have_no_preview() {
    assert!(chip_preview(&chip("src/a.rs", None, None)).is_none());
    assert!(chip_preview(&chip("src/a.rs", None, Some(""))).is_none());
    assert!(!has_preview_content(&chip("src/a.rs", None, None)));
    assert!(has_preview_content(&chip("clipboard", None, Some("x"))));
}

#[test]
fn names_the_source_of_each_kind_of_chip() {
    let source = |chip: &ContextAttachment| chip_preview(chip).map(|p| p.source);
    assert_eq!(
        source(&chip("clipboard/paste-1", None, Some("a"))).as_deref(),
        Some("Pasted text")
    );
    assert_eq!(
        source(&chip("terminal", None, Some("a"))).as_deref(),
        Some("Terminal")
    );
    assert_eq!(
        source(&chip("src/foo.rs", Some((120, 145)), Some("a"))).as_deref(),
        Some("src/foo.rs:120-145")
    );
    assert_eq!(
        source(&chip("src/foo.rs", Some((7, 7)), Some("a"))).as_deref(),
        Some("src/foo.rs:7")
    );
    assert_eq!(
        source(&chip("src/foo.rs", None, Some("a"))).as_deref(),
        Some("src/foo.rs")
    );
    let mut skill = chip("", None, Some("do it"));
    skill.prompt_skill = true;
    assert_eq!(source(&skill).as_deref(), Some("Saved prompt"));
}

#[test]
fn counts_lines_and_keeps_the_full_text() {
    let preview = chip_preview(&chip("clipboard", None, Some("a\nb\nc\n")));
    let preview = preview.expect("snippet chips have a preview");
    assert_eq!(preview.line_summary.as_deref(), Some("3 lines"));
    assert_eq!(preview.lines, ["a", "b", "c"]);
    assert_eq!(preview.full_text.as_deref(), Some("a\nb\nc\n"));
    assert!(preview.cut_note.is_none());

    let one = chip_preview(&chip("clipboard", None, Some("only"))).expect("preview");
    assert_eq!(one.line_summary.as_deref(), Some("1 line"));
}

#[test]
fn cuts_long_lines_but_keeps_the_full_text_for_copy() {
    let long = "x".repeat(MAX_PREVIEW_LINE_CHARS + 50);
    let preview = chip_preview(&chip("clipboard", None, Some(&long))).expect("preview");
    let line = preview.lines.first().expect("one line");
    assert_eq!(line.chars().count(), MAX_PREVIEW_LINE_CHARS + 1);
    assert!(line.ends_with('…'));
    assert!(preview.cut_note.is_some());
    assert_eq!(preview.full_text.as_deref(), Some(long.as_str()));

    let exact = "y".repeat(MAX_PREVIEW_LINE_CHARS);
    let preview = chip_preview(&chip("clipboard", None, Some(&exact))).expect("preview");
    assert!(preview.cut_note.is_none());
}

#[test]
fn limits_the_shown_lines_of_huge_pastes() {
    let text = "l\n".repeat(MAX_PREVIEW_LINES + 5);
    let preview = chip_preview(&chip("clipboard", None, Some(&text))).expect("preview");
    assert_eq!(preview.lines.len(), MAX_PREVIEW_LINES);
    assert_eq!(
        preview.line_summary,
        Some(format!("{} lines", MAX_PREVIEW_LINES + 5))
    );
    assert!(preview.cut_note.is_some_and(|n| n.contains("first")));
}

#[test]
fn tabs_are_shown_as_spaces() {
    let preview = chip_preview(&chip("clipboard", None, Some("a\tb"))).expect("preview");
    assert_eq!(preview.lines, ["a b"]);
}
