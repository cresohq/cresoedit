use proptest::prelude::*;

use super::super::encode::encode_field;
use super::super::*;
use super::edits::apply;
use super::{parse, rows};
use creso_core::Rope;

/// Text built from the characters that matter to the parser, plus a multi-byte one.
fn text() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop::sample::select(vec!['a', 'b', ',', ';', '"', '\n', '\r', 'é', ' ']),
        0..60,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

fn value() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop::sample::select(vec!['x', '0', ',', '"', '\n', '\r', 'ß', '=', ' ']),
        0..8,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

/// The byte offset of the `index`-th character boundary (clamped to the end).
fn boundary(text: &str, index: usize) -> usize {
    text.char_indices()
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()))
        .nth(index)
        .unwrap_or(text.len())
}

proptest! {
    #[test]
    fn patching_an_edit_matches_parsing_the_new_text(
        before in text(),
        from in 0usize..64,
        removed in 0usize..12,
        inserted in text().prop_map(|text| text.chars().take(6).collect::<String>()),
        semicolons in any::<bool>(),
    ) {
        let delimiter = if semicolons { Delimiter::Semicolon } else { Delimiter::Comma };
        let start = boundary(&before, from);
        let old_end = boundary(&before, from + removed).max(start);
        let mut after = before.clone();
        after.replace_range(start..old_end, &inserted);
        let (mut table, _) = parse(&before, delimiter);
        let original = table.clone();
        let rope = Rope::from_str(&after);
        if table.patch(start, old_end, start + inserted.len(), &rope) {
            prop_assert_eq!(&table, &Table::parse(&rope, delimiter).map_err(|e| TestCaseError::fail(e.to_string()))?);
        } else {
            prop_assert_eq!(&table, &original);
        }
    }

    #[test]
    fn encoded_values_read_back_unchanged(
        block in proptest::collection::vec(proptest::collection::vec(value(), 1..4), 0..5),
    ) {
        let mut text = String::new();
        for row in &block {
            let fields: Vec<String> = row
                .iter()
                .map(|value| encode_field(value, Delimiter::Comma, false).into_owned())
                .collect();
            text.push_str(&fields.join(","));
            text.push('\n');
        }
        let (table, rope) = parse(&text, Delimiter::Comma);
        prop_assert_eq!(rows(&table, &rope), block);
    }

    #[test]
    fn setting_a_cell_changes_only_that_cell(
        before in text(),
        row in 0usize..6,
        column in 0usize..4,
        new_value in value(),
    ) {
        let (table, rope) = parse(&before, Delimiter::Comma);
        let old_rows = rows(&table, &rope);
        let mut changes = CellChanges::new();
        changes.entry(row).or_default().insert(column, new_value.clone());
        let after = apply(&before, &set_cells(&table, &rope, &changes));
        let (edited, edited_rope) = parse(&after, Delimiter::Comma);
        prop_assert_eq!(edited.value(&edited_rope, row, column), new_value);
        for (index, cells) in old_rows.iter().enumerate() {
            for (other, old) in cells.iter().enumerate() {
                if (index, other) != (row, column) {
                    prop_assert_eq!(&edited.value(&edited_rope, index, other), old);
                }
            }
        }
    }

    #[test]
    fn sorting_keeps_every_row_and_the_header(before in text(), column in 0usize..3) {
        let (table, rope) = parse(&before, Delimiter::Comma);
        let order = sort_permutation(&table, &rope, column, SortOrder::Descending, 1);
        let Some(edit) = sort_rows(&table, &rope, &order, 1) else {
            return Ok(());
        };
        let after = apply(&before, &[edit]);
        let (sorted, sorted_rope) = parse(&after, Delimiter::Comma);
        let texts = |table: &Table, rope: &Rope| {
            let mut all: Vec<String> =
                (1..table.row_count()).map(|row| table.record_text(rope, row)).collect();
            all.sort();
            all
        };
        prop_assert_eq!(sorted.record_text(&sorted_rope, 0), table.record_text(&rope, 0));
        prop_assert_eq!(texts(&sorted, &sorted_rope), texts(&table, &rope));
    }
}
