//! Keep color swatches aligned with buffer edits until the next scan replaces them.

use creso_extensions::color_api::ColorMatch;

/// Applies one edit (`start..old_end` replaced by `start..new_end`, in byte offsets) to `matches`.
///
/// Literals that the edit touches are dropped, because their text may have changed; literals
/// after it shift by the length delta. This keeps untouched swatches on screen while typing
/// instead of clearing all of them until the debounced rescan finishes.
pub(crate) fn shift_color_matches(
    matches: &mut Vec<ColorMatch>,
    start: usize,
    old_end: usize,
    new_end: usize,
) {
    matches.retain_mut(|found| {
        if found.range.end < start {
            return true;
        }
        if found.range.start > old_end {
            let offset = |pos: usize| pos - old_end + new_end;
            found.range = offset(found.range.start)..offset(found.range.end);
            return true;
        }
        false
    });
}

#[cfg(test)]
mod tests {
    use super::{ColorMatch, shift_color_matches};

    fn matches(ranges: &[std::ops::Range<usize>]) -> Vec<ColorMatch> {
        ranges
            .iter()
            .map(|range| ColorMatch {
                range: range.clone(),
                rgba: [0, 0, 0, 255],
            })
            .collect()
    }

    fn ranges(found: &[ColorMatch]) -> Vec<std::ops::Range<usize>> {
        found.iter().map(|m| m.range.clone()).collect()
    }

    #[test]
    fn insertion_shifts_later_literals_and_keeps_earlier_ones() {
        let mut found = matches(&[0..4, 10..14]);
        shift_color_matches(&mut found, 6, 6, 9);
        assert_eq!(ranges(&found), vec![0..4, 13..17]);
    }

    #[test]
    fn deletion_shifts_later_literals_left() {
        let mut found = matches(&[0..4, 10..14]);
        shift_color_matches(&mut found, 5, 8, 5);
        assert_eq!(ranges(&found), vec![0..4, 7..11]);
    }

    #[test]
    fn edits_inside_or_touching_a_literal_drop_it() {
        let mut found = matches(&[0..4, 10..14, 20..24]);
        // Typing right after `#fff` or right before the next literal may change both.
        shift_color_matches(&mut found, 4, 4, 5);
        assert_eq!(ranges(&found), vec![11..15, 21..25]);
        shift_color_matches(&mut found, 12, 13, 12);
        assert_eq!(ranges(&found), vec![20..24]);
        shift_color_matches(&mut found, 20, 20, 21);
        assert_eq!(ranges(&found), Vec::<std::ops::Range<usize>>::new());
    }

    #[test]
    fn whole_buffer_replacement_drops_everything() {
        let mut found = matches(&[0..4, 10..14]);
        shift_color_matches(&mut found, 0, 14, 3);
        assert_eq!(ranges(&found), Vec::<std::ops::Range<usize>>::new());
    }
}
