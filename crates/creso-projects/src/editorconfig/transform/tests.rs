use proptest::prelude::*;

use super::SaveTransforms;
use crate::editorconfig::EditorConfigProperties;

const TRIM: SaveTransforms = SaveTransforms {
    trim_trailing_whitespace: true,
    insert_final_newline: None,
};

fn final_newline(insert: bool) -> SaveTransforms {
    SaveTransforms {
        trim_trailing_whitespace: false,
        insert_final_newline: Some(insert),
    }
}

#[test]
fn trims_whitespace_before_line_breaks() {
    assert_eq!(TRIM.apply("a  \n\tb\t\n  \nc "), "a\n\tb\n\nc");
    assert_eq!(TRIM.apply("a \r\nb\u{a0}\r\n"), "a\r\nb\r\n");
}

#[test]
fn stray_carriage_returns_before_trailing_spaces_are_trimmed_once() {
    let once = TRIM.apply(" \r \nx");
    assert_eq!(once, "\nx");
    assert_eq!(TRIM.apply(&once), once);
}

#[test]
fn unchanged_text_is_borrowed() {
    assert!(matches!(
        TRIM.apply("a\nb\n"),
        std::borrow::Cow::Borrowed(_)
    ));
    assert!(matches!(
        final_newline(true).apply("a\n"),
        std::borrow::Cow::Borrowed(_)
    ));
    assert!(matches!(
        final_newline(false).apply("a"),
        std::borrow::Cow::Borrowed(_)
    ));
}

#[test]
fn inserts_or_removes_the_final_newline() {
    assert_eq!(final_newline(true).apply("a"), "a\n");
    assert_eq!(final_newline(true).apply("a\r\nb"), "a\r\nb\r\n");
    assert_eq!(final_newline(true).apply(""), "");
    assert_eq!(final_newline(true).apply("a\n\n"), "a\n\n");
    assert_eq!(final_newline(false).apply("a\n\r\n\n"), "a");
}

#[test]
fn trimming_runs_before_the_final_newline_rule() {
    let both = SaveTransforms {
        trim_trailing_whitespace: true,
        insert_final_newline: Some(false),
    };
    assert_eq!(both.apply("a\n  \n"), "a");
}

#[test]
fn save_transforms_only_exist_when_configured() {
    let mut props = EditorConfigProperties::default();
    assert_eq!(props.save_transforms(), None);
    props.trim_trailing_whitespace = Some(false);
    assert_eq!(props.save_transforms(), None);
    props.insert_final_newline = Some(false);
    assert_eq!(props.save_transforms(), Some(final_newline(false)));
}

proptest! {
    #[test]
    fn trimming_is_idempotent_and_keeps_line_count(text in "[a-z \t\r\n]{0,64}") {
        let once = TRIM.apply(&text).into_owned();
        prop_assert_eq!(once.matches('\n').count(), text.matches('\n').count());
        prop_assert_eq!(TRIM.apply(&once).into_owned(), once.as_str());
        for line in once.split('\n') {
            let body = line.strip_suffix('\r').unwrap_or(line);
            prop_assert!(!body.ends_with([' ', '\t']));
        }
    }

    #[test]
    fn final_newline_rules_are_idempotent(text in "[a-z \n]{0,32}") {
        let added = final_newline(true).apply(&text).into_owned();
        prop_assert!(added.is_empty() || added.ends_with('\n'));
        prop_assert_eq!(final_newline(true).apply(&added).into_owned(), added.as_str());
        let removed = final_newline(false).apply(&text).into_owned();
        prop_assert!(!removed.ends_with('\n'));
        prop_assert_eq!(final_newline(false).apply(&removed).into_owned(), removed.as_str());
    }
}
