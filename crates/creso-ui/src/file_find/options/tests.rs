use std::rc::Rc;

use creso_kit::base::input::{Rope, SearchQueryMatcher};

use super::{FindOptions, expand_replacement};

fn found<'a>(matcher: &dyn SearchQueryMatcher, text: &'a str) -> Vec<&'a str> {
    matcher
        .find_ranges(text)
        .into_iter()
        .filter_map(|range| text.get(range))
        .collect()
}

#[test]
fn both_toggles_off_leave_the_editor_search_in_charge() {
    let mut options = FindOptions::default();
    assert!(options.matcher("foo", false).is_none());
    assert_eq!(options.error(), None);
    assert!(options.regex_pattern().is_none());
}

#[test]
fn whole_word_and_regex_matches_follow_the_toggles() -> Result<(), Box<dyn std::error::Error>> {
    let text = "foo foobar\r\nFOO_1 foo2 Foo";
    let mut options = FindOptions {
        whole_word: true,
        ..FindOptions::default()
    };
    let matcher = options
        .matcher("foo", false)
        .ok_or("whole word needs a matcher")?;
    assert_eq!(found(matcher.as_ref(), text), ["foo", "Foo"]);

    options.regex = true;
    let matcher = options
        .matcher(r"foo\d", true)
        .ok_or("regex needs a matcher")?;
    assert_eq!(found(matcher.as_ref(), text), ["foo2"]);
    assert!(options.regex_pattern().is_some());
    Ok(())
}

#[test]
fn the_same_query_reuses_the_compiled_matcher() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = FindOptions {
        regex: true,
        ..FindOptions::default()
    };
    let first = options.matcher("a+", false).ok_or("matcher")?;
    let again = options.matcher("a+", false).ok_or("matcher")?;
    assert!(
        Rc::ptr_eq(&first, &again),
        "the editor keeps the current match"
    );

    let case_changed = options.matcher("a+", true).ok_or("matcher")?;
    assert!(!Rc::ptr_eq(&first, &case_changed));
    Ok(())
}

#[test]
fn an_invalid_regex_matches_nothing_and_reports_the_error() -> Result<(), Box<dyn std::error::Error>>
{
    let mut options = FindOptions {
        regex: true,
        ..FindOptions::default()
    };
    let matcher = options.matcher("[a-", false).ok_or("matcher")?;
    assert_eq!(found(matcher.as_ref(), "a-b"), Vec::<&str>::new());
    let error = options.error().ok_or("error expected")?;
    assert!(error.starts_with("Invalid regex: "), "{error}");
    assert!(options.regex_pattern().is_none());

    // Fixing the query clears the error; turning Regex off drops the matcher.
    options.matcher("[a-]", false).ok_or("matcher")?;
    assert_eq!(options.error(), None);
    options.regex = false;
    assert!(options.matcher("[a-", false).is_none());
    assert_eq!(options.error(), None);
    Ok(())
}

#[test]
fn replacements_expand_capture_groups_of_the_match() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = FindOptions {
        regex: true,
        ..FindOptions::default()
    };
    options.matcher(r"(\w+): (?P<ty>\w+)", true);
    let pattern = options.regex_pattern().ok_or("pattern")?;
    let text = Rope::from("fn f(\r\n    a: u8,\r\n    bb: i32)");
    let source = text.to_string();
    let start = source.find("bb").ok_or("match")?;
    let end = start + "bb: i32".len();
    assert_eq!(
        expand_replacement(pattern, &text, start..end, "${ty} $1"),
        "i32 bb"
    );
    Ok(())
}
