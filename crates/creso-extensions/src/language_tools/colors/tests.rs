use std::ops::Range;

use creso_core::Rope;
use creso_extension_api::language::ColorDecoration;
use proptest::prelude::*;

use super::{DocumentColors, check_colors};

/// Colors at `(start, end)` byte pairs.
fn colors(ranges: &[(usize, usize)]) -> DocumentColors {
    let mut colors = DocumentColors::default();
    colors.replace(
        ranges
            .iter()
            .map(|&(start, end)| ColorDecoration {
                range: start..end,
                rgba: [0, 0, 0, 255],
            })
            .collect(),
    );
    colors
}

fn ranges(colors: &DocumentColors) -> Vec<Range<usize>> {
    colors
        .items()
        .iter()
        .map(|color| color.range.clone())
        .collect()
}

#[test]
fn insertion_shifts_later_literals_and_keeps_earlier_ones() {
    let mut found = colors(&[(0, 4), (10, 14)]);
    found.edit(&(6..6), 3);
    assert_eq!(ranges(&found), vec![0..4, 13..17]);
}

#[test]
fn deletion_shifts_later_literals_left() {
    let mut found = colors(&[(0, 4), (10, 14)]);
    found.edit(&(5..8), 0);
    assert_eq!(ranges(&found), vec![0..4, 7..11]);
}

#[test]
fn edits_inside_or_touching_a_literal_drop_it() {
    let mut found = colors(&[(0, 4), (10, 14), (20, 24)]);
    // Typing right after `#fff` or right before the next literal may change both.
    found.edit(&(4..4), 1);
    assert_eq!(ranges(&found), vec![11..15, 21..25]);
    found.edit(&(12..13), 0);
    assert_eq!(ranges(&found), vec![20..24]);
    found.edit(&(20..20), 1);
    assert!(found.is_empty());
}

#[test]
fn whole_text_replacement_drops_everything() {
    let mut found = colors(&[(0, 4), (10, 14)]);
    found.edit(&(0..14), 3);
    assert!(found.is_empty());
}

#[test]
fn lookup_finds_the_literal_under_an_offset() {
    let found = colors(&[(2, 6), (10, 14)]);
    assert_eq!(found.at(2).map(|color| color.range.clone()), Some(2..6));
    assert_eq!(found.at(5).map(|color| color.range.clone()), Some(2..6));
    assert!(found.at(6).is_none());
    assert!(found.at(1).is_none());
    assert_eq!(found.at(13).map(|color| color.range.clone()), Some(10..14));
    assert!(found.at(14).is_none());
}

#[test]
fn replace_reports_whether_the_colors_changed() {
    let mut found = colors(&[(0, 4)]);
    assert!(!found.replace(colors(&[(0, 4)]).items().to_vec()));
    assert!(found.replace(Vec::new()));
    assert!(!found.clear());
    found.replace(colors(&[(1, 2)]).items().to_vec());
    assert!(found.clear());
}

#[test]
fn reported_colors_must_fit_the_text_and_its_characters() {
    let text = Rope::from("é #abc");
    assert!(check_colors(colors(&[(3, 7)]).items(), &text).is_ok());
    assert!(check_colors(colors(&[(1, 7)]).items(), &text).is_err());
    assert!(check_colors(colors(&[(3, 8)]).items(), &text).is_err());
    assert!(check_colors(colors(&[(3, 7), (3, 7)]).items(), &text).is_err());
}

proptest! {
    /// After any edit the colors stay ordered and disjoint, and every color that survives keeps
    /// its length.
    #[test]
    fn edits_keep_colors_ordered_and_sized(
        starts in proptest::collection::btree_set(0usize..400, 0..20),
        edit_start in 0usize..420,
        removed in 0usize..30,
        new_len in 0usize..30,
    ) {
        let ranges_before: Vec<(usize, usize)> =
            starts.iter().map(|start| (start * 5, start * 5 + 3)).collect();
        let mut found = colors(&ranges_before);
        found.edit(&(edit_start..edit_start + removed), new_len);
        let after = ranges(&found);
        prop_assert!(after.iter().zip(after.iter().skip(1)).all(|(a, b)| a.end <= b.start));
        prop_assert!(after.iter().all(|range| range.len() == 3));
        prop_assert!(after.len() <= ranges_before.len());
    }
}
