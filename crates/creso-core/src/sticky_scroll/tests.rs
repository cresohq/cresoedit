use super::{PinnedScope, StickyScrollCache, pin_tops, pinned_scopes, row_count};
use proptest::prelude::*;

type Scope = (usize, usize);

fn lines(scope: &Scope) -> (usize, usize) {
    *scope
}

/// Rows of an unfolded, unwrapped viewport whose top row shows `top`.
fn rows_from(top: usize, count: usize) -> Vec<usize> {
    (top..top + count).collect()
}

fn pinned_lines(scopes: &[Scope], top: usize, max: usize) -> Vec<usize> {
    pinned_scopes(scopes, lines, &rows_from(top, max + 2), max)
        .iter()
        .map(|pin| pin.line)
        .collect()
}

/// ```text
///  0 mod a {
///  1     fn b() {
///  2         if c {
///  3             x
///  4             y
///  5         }
///  6     }
///  7     fn d() {
///  8         z
///  9     }
/// 10 }
/// ```
const NESTED: &[Scope] = &[(0, 10), (1, 6), (2, 5), (7, 9)];

#[test]
fn nothing_is_pinned_at_the_top_of_the_file() {
    assert_eq!(pinned_lines(NESTED, 0, 5), Vec::<usize>::new());
}

#[test]
fn enclosing_scopes_are_pinned_outermost_first() {
    // Line 0 scrolled off: `mod a` covers line 1, so `fn b` is pinned, which covers line 2...
    assert_eq!(pinned_lines(NESTED, 1, 5), vec![0, 1, 2]);
    assert_eq!(pinned_lines(NESTED, 3, 5), vec![0, 1, 2]);
    assert_eq!(pinned_lines(NESTED, 8, 5), vec![0, 7]);
}

#[test]
fn a_scope_whose_first_line_is_visible_below_the_pins_is_not_pinned() {
    // Row 1 shows line 7 (`fn d`) in full, so only `mod a` is pinned.
    assert_eq!(pinned_lines(NESTED, 6, 5), vec![0]);
}

#[test]
fn max_lines_keeps_the_outermost_scopes() {
    assert_eq!(pinned_lines(NESTED, 3, 2), vec![0, 1]);
    assert_eq!(pinned_lines(NESTED, 3, 1), vec![0]);
    assert_eq!(pinned_lines(NESTED, 3, 0), Vec::<usize>::new());
}

#[test]
fn single_line_scopes_and_empty_input_pin_nothing() {
    assert_eq!(pinned_lines(&[(0, 0), (1, 1)], 2, 5), Vec::<usize>::new());
    assert_eq!(pinned_lines(&[], 4, 5), Vec::<usize>::new());
    assert_eq!(pinned_scopes(NESTED, lines, &[], 5), Vec::new());
}

#[test]
fn a_scope_ending_under_its_pin_is_released_by_the_next_row() {
    // Rows show lines 4, 5, 6, ...: `if c` ends above row 2, `fn b` ends in row 2.
    let pins = pinned_scopes(NESTED, lines, &rows_from(4, 7), 5);
    assert_eq!(
        pins,
        vec![
            PinnedScope {
                line: 0,
                end_line: 10,
                release_row: None,
            },
            PinnedScope {
                line: 1,
                end_line: 6,
                release_row: Some(3),
            },
        ]
    );
}

#[test]
fn folded_rows_are_followed_through_the_row_list() {
    // `fn b` (1..=6) is folded: rows show 0, 1, 7, 8, 9, 10.
    let rows = [1, 7, 8, 9, 10];
    let pins = pinned_scopes(NESTED, lines, &rows, 5);
    // Row 0 shows the folded header of `fn b`, so only `mod a` is pinned.
    assert_eq!(pins.iter().map(|p| p.line).collect::<Vec<_>>(), vec![0]);
    let rows = [7, 8, 9, 10];
    let pins = pinned_scopes(NESTED, lines, &rows, 5);
    assert_eq!(pins.iter().map(|p| p.line).collect::<Vec<_>>(), vec![0, 7]);
}

#[test]
fn soft_wrapped_rows_repeat_their_line() {
    // Line 3 wraps over two rows.
    let rows = [3, 3, 4, 5, 6];
    let pins = pinned_scopes(NESTED, lines, &rows, 5);
    assert_eq!(
        pins.iter().map(|p| p.line).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
}

#[test]
fn pins_rest_in_their_slots_until_released() {
    let pins = [
        PinnedScope {
            line: 0,
            end_line: 10,
            release_row: None,
        },
        PinnedScope {
            line: 1,
            end_line: 6,
            release_row: Some(3),
        },
    ];
    let tops: Vec<_> = pin_tops(&pins, 0.25).collect();
    assert_eq!(tops, vec![(0, 0.0), (1, 1.0)]);
}

#[test]
fn a_released_pin_slides_up_with_the_scroll() {
    let pins = [
        PinnedScope {
            line: 0,
            end_line: 10,
            release_row: None,
        },
        PinnedScope {
            line: 1,
            end_line: 6,
            release_row: Some(2),
        },
    ];
    let at = |fraction| pin_tops(&pins, fraction).nth(1).map(|(_, top)| top);
    assert_eq!(at(0.0), Some(1.0));
    assert_eq!(at(0.5), Some(0.5));
    assert_eq!(at(0.75), Some(0.25));
    // Out-of-range fractions are clamped instead of moving the pin past its slot.
    assert_eq!(at(-3.0), Some(1.0));
    assert_eq!(at(f32::NAN), Some(1.0));
}

#[test]
fn the_cache_recomputes_only_when_the_key_changes() {
    let mut cache = StickyScrollCache::default();
    let mut computed = 0;
    let mut compute = |top: usize| {
        computed += 1;
        pinned_scopes(NESTED, lines, &rows_from(top, 7), 5)
    };
    let first = cache.pins(3, || compute(3)).to_vec();
    let again = cache.pins(3, || compute(3)).to_vec();
    assert_eq!(first, again);
    let moved = cache.pins(8, || compute(8)).to_vec();
    assert_ne!(first, moved);
    assert_eq!(computed, 2);
}

/// Properly nested scopes, sorted by start line with unique starts, like tree-sitter fold ranges.
fn nested_scopes() -> impl Strategy<Value = (Vec<Scope>, usize)> {
    (1usize..120).prop_flat_map(|len| {
        proptest::collection::vec((0..len, 1..40usize), 0..30).prop_map(move |raw| {
            let mut scopes: Vec<Scope> = Vec::new();
            for (start, span) in raw {
                let end = (start + span).min(len - 1);
                if end <= start || scopes.iter().any(|&(s, _)| s == start) {
                    continue;
                }
                // Keep only scopes that nest with every scope already taken.
                let nests = scopes.iter().all(|&(s, e)| {
                    end < s || start > e || (start > s && end <= e) || (start < s && end >= e)
                });
                if nests {
                    scopes.push((start, end));
                }
            }
            scopes.sort_unstable();
            (scopes, len)
        })
    })
}

proptest! {
    #[test]
    fn pins_are_nested_enclosing_scopes_outermost_first(
        (scopes, len) in nested_scopes(),
        top_seed in 0usize..1000,
        max in 0usize..12,
    ) {
        let top = top_seed % len;
        let rows: Vec<usize> = (top..len).take(max + 2).collect();
        let pins = pinned_scopes(&scopes, lines, &rows, max);
        prop_assert!(pins.len() <= max);
        for (pin, &under) in pins.iter().zip(&rows) {
            prop_assert!(scopes.contains(&(pin.line, pin.end_line)));
            prop_assert!(pin.line < under && under <= pin.end_line);
        }
        for (slot, pin) in pins.iter().enumerate() {
            if let Some(release) = pin.release_row {
                prop_assert!(release > slot);
                prop_assert!(rows.get(release).is_some_and(|&line| line > pin.end_line));
                prop_assert!(rows.get(release - 1).is_some_and(|&line| line <= pin.end_line));
            }
        }
        for (outer, inner) in pins.iter().zip(pins.iter().skip(1)) {
            prop_assert!(outer.line < inner.line);
            prop_assert!(inner.end_line <= outer.end_line);
        }
    }

    #[test]
    fn no_outer_enclosing_scope_is_skipped(
        (scopes, len) in nested_scopes(),
        top_seed in 0usize..1000,
    ) {
        let top = top_seed % len;
        let rows: Vec<usize> = (top..len).take(14).collect();
        let pins = pinned_scopes(&scopes, lines, &rows, 12);
        // The first pin is the outermost scope enclosing the top line, when there is one.
        let outermost = scopes
            .iter()
            .copied()
            .find(|&(start, end)| start < top && top <= end);
        prop_assert_eq!(pins.first().map(|p| (p.line, p.end_line)), outermost);
    }

    #[test]
    fn pin_tops_never_leave_their_slot_and_keep_their_order(
        (scopes, len) in nested_scopes(),
        top_seed in 0usize..1000,
        fraction in 0.0f32..1.0,
    ) {
        let top = top_seed % len;
        let rows: Vec<usize> = (top..len).take(12).collect();
        let pins = pinned_scopes(&scopes, lines, &rows, 10);
        let tops: Vec<f32> = pin_tops(&pins, fraction).map(|(_, top)| top).collect();
        for (slot, &top) in tops.iter().enumerate() {
            prop_assert!(top <= row_count(slot));
            prop_assert!(top >= row_count(slot) - 1.0);
        }
        // Inner scopes end no later than outer ones, so they are never pushed less.
        for (outer, inner) in tops.iter().zip(tops.iter().skip(1)) {
            prop_assert!(inner - outer <= 1.0 + f32::EPSILON, "{outer} then {inner}");
        }
    }
}
