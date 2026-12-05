use super::{OccurrencePlan, all_occurrences_plan, word_range_at};

#[test]
fn selects_every_literal_match_starting_after_the_selection() {
    let text = "foo bar foo baz foo";
    assert_eq!(
        all_occurrences_plan(text, 8..11, 500),
        Some(OccurrencePlan {
            primary: 8..11,
            others: vec![16..19, 0..3],
            truncated: false,
        })
    );
}

#[test]
fn matching_is_literal_and_case_sensitive() {
    let text = "Foo foobar foo";
    let plan = all_occurrences_plan(text, 11..14, 500);
    let others = plan.map_or_else(Vec::new, |plan| plan.others);
    assert_eq!((others.len(), others.first()), (1, Some(&(4..7))));
}

#[test]
fn empty_selection_uses_the_word_under_the_caret() {
    let text = "let value = value + other_value;";
    let plan = all_occurrences_plan(text, 6..6, 500);
    assert_eq!(
        plan,
        Some(OccurrencePlan {
            primary: 4..9,
            others: vec![12..17, 26..31],
            truncated: false,
        })
    );
}

#[test]
fn empty_selection_outside_a_word_selects_nothing() {
    assert_eq!(all_occurrences_plan("a  + b", 2..2, 500), None);
    assert_eq!(all_occurrences_plan("", 0..0, 500), None);
}

#[test]
fn invalid_selections_select_nothing() {
    assert_eq!(all_occurrences_plan("äb", 1..2, 500), None);
    assert_eq!(all_occurrences_plan("ab", 1..9, 500), None);
}

#[test]
fn a_single_occurrence_keeps_only_the_primary_selection() {
    let plan = all_occurrences_plan("unique word", 0..6, 500);
    assert_eq!(
        plan.map(|plan| (plan.others.len(), plan.truncated)),
        Some((0, false))
    );
}

#[test]
fn stops_at_the_cursor_limit_and_reports_it() -> Result<(), &'static str> {
    let text = "word\n".repeat(20);
    let plan = all_occurrences_plan(&text, 0..4, 5).ok_or("expected a plan")?;
    assert!(plan.truncated);
    assert_eq!(plan.others, vec![5..9, 10..14, 15..19, 20..24]);

    let exact = all_occurrences_plan(&"word\n".repeat(5), 0..4, 5);
    assert_eq!(
        exact.map(|plan| (plan.others.len(), plan.truncated)),
        Some((4, false))
    );
    Ok(())
}

#[test]
fn touching_matches_stay_separate_cursors() {
    let plan = all_occurrences_plan("aa aa aaa", 3..4, 500);
    assert_eq!(plan.map(|plan| plan.others), Some(vec![6..7, 8..9, 0..1]));
}

#[test]
fn word_boundaries_handle_unicode_and_underscores() {
    let text = "größe_x + y";
    assert_eq!(word_range_at(text, 0), Some(0..9));
    assert_eq!(word_range_at(text, 9), Some(0..9));
    assert_eq!(word_range_at(text, 3), None);
    assert_eq!(word_range_at(text, 10), None);
    assert_eq!(word_range_at(text, text.len()), Some(12..13));
}
