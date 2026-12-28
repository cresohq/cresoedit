//! Tests the `kit/creso-kit-component` patch in `SyntaxHighlighter::update_edits`:
//! a timed-out synchronous parse must reset the Tree-sitter parser before the
//! next edit instead of resuming the cancelled parse against different text
//! (or eagerly calling `parser.parse("", None).unwrap()`).

use std::fmt::Write as _;
use std::time::Duration;

use creso_kit::component::highlighter::SyntaxHighlighter;
use creso_kit::component::input::HighlightStyleResolver;
use creso_kit::{HighlightStyle, rgb};
use tree_sitter::{InputEdit, Point};

struct TestColors;

impl HighlightStyleResolver for TestColors {
    fn style(&self, _: &str) -> Option<HighlightStyle> {
        Some(HighlightStyle {
            color: Some(rgb(0x35_92_ff).into()),
            ..HighlightStyle::default()
        })
    }
}

fn large_json(entries: usize) -> String {
    let mut json = String::from("{\n");
    for index in 0..entries {
        let comma = if index + 1 < entries { "," } else { "" };
        let _ = writeln!(json, "  \"key_{index}\": \"value_{index}\"{comma}");
    }
    json.push_str("}\n");
    json
}

#[test]
fn timed_out_initial_parse_resets_parser_before_next_update() {
    let large = large_json(1500);
    let mut highlighter = SyntaxHighlighter::new("json");

    assert!(
        !highlighter.update(None, &large.into(), Some(Duration::ZERO)),
        "expected zero-budget parse of large JSON to time out",
    );
    assert!(
        highlighter.tree().is_none(),
        "an initial timeout should leave no synthetic empty tree behind",
    );

    let small = "{\n  \"ok\": true,\n  \"count\": 42\n}\n";
    assert!(highlighter.update(None, &small.into(), None));

    let mut fresh = SyntaxHighlighter::new("json");
    assert!(fresh.update(None, &small.into(), None));
    assert_eq!(
        highlighter.tree().map(|tree| tree.root_node().to_sexp()),
        fresh.tree().map(|tree| tree.root_node().to_sexp()),
    );
    assert!(
        highlighter
            .styles(&(0..small.len()), &TestColors)
            .iter()
            .any(|(_, style)| style.color.is_some()),
    );
}

#[test]
fn timed_out_incremental_edit_preserves_old_tree_and_recovers()
-> Result<(), Box<dyn std::error::Error>> {
    let initial = large_json(1500);
    let mut highlighter = SyntaxHighlighter::new("json");
    assert!(highlighter.update(None, &initial.clone().into(), None));

    // Delete a large multi-line selection (like selecting lines and pressing
    // Backspace) under a zero timeout so tree-sitter cancels mid-parse.
    let first_start = initial.find("  \"key_5\":").ok_or("missing key_5")?;
    let first_end = initial.find("  \"key_1400\":").ok_or("missing key_1400")?;
    let mut after_first = initial;
    after_first.replace_range(first_start..first_end, "");
    let first_edit = InputEdit {
        start_byte: first_start,
        old_end_byte: first_end,
        new_end_byte: first_start,
        start_position: Point::new(6, 0),
        old_end_position: Point::new(1401, 0),
        new_end_position: Point::new(6, 0),
    };
    assert!(
        !highlighter.update(
            Some(first_edit),
            &after_first.clone().into(),
            Some(Duration::ZERO),
        ),
        "expected zero-budget incremental parse to time out",
    );
    assert!(
        highlighter.tree().is_some(),
        "stale tree should stay available while background parsing runs",
    );

    // A follow-up edit must start a fresh parse from the edited tree rather
    // than resuming the cancelled parse.
    let second_start = after_first.find("  \"key_1\":").ok_or("missing key_1")?;
    let second_end = after_first.find("  \"key_4\":").ok_or("missing key_4")?;
    let mut after_second = after_first;
    after_second.replace_range(second_start..second_end, "");
    let second_edit = InputEdit {
        start_byte: second_start,
        old_end_byte: second_end,
        new_end_byte: second_start,
        start_position: Point::new(2, 0),
        old_end_position: Point::new(5, 0),
        new_end_position: Point::new(2, 0),
    };
    assert!(highlighter.update(Some(second_edit), &after_second.clone().into(), None));

    let mut fresh = SyntaxHighlighter::new("json");
    assert!(fresh.update(None, &after_second.clone().into(), None));
    assert!(
        highlighter
            .tree()
            .is_some_and(|tree| !tree.root_node().has_error()),
    );
    assert_eq!(
        highlighter.tree().map(|tree| tree.root_node().to_sexp()),
        fresh.tree().map(|tree| tree.root_node().to_sexp()),
    );
    assert!(
        highlighter
            .styles(&(0..after_second.len()), &TestColors)
            .iter()
            .any(|(_, style)| style.color.is_some()),
    );
    Ok(())
}
