use super::*;

#[gpui::test]
fn textarea_decorations_follow_edits_and_render(cx: &mut gpui::TestAppContext) {
    use crate::input::InputExtras as _;

    cx.update(crate::init);
    let (state, cx) = cx.add_window_view(|window, cx| {
        crate::input::TextareaState::new(window, cx).default_value("héllo world")
    });
    let bold = HighlightStyle {
        font_weight: Some(gpui::FontWeight::BOLD),
        ..Default::default()
    };
    let ranges = |cx: &mut gpui::VisualTestContext| {
        state.read_with(cx, |state, _| {
            state
                .decorations()
                .iter()
                .map(|decoration| decoration.range.clone())
                .collect::<Vec<_>>()
        })
    };
    state.update(cx, |state, cx| {
        state.set_decorations(
            vec![
                TextDecoration::new(2..4, bold),
                TextDecoration::new(7..12, bold),
                TextDecoration::new(100..200, bold),
            ],
            cx,
        );
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(ranges(cx), vec![1..4, 7..12]);

    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.set_selected_range(0..0, cx);
            state.insert("ab", window, cx);
            state.set_selected_range(5..5, cx);
            state.insert("x", window, cx);
            state.set_selected_range(9..14, cx);
            state.replace("", window, cx);
        })
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(state.read_with(cx, |state, _| state.value()), "abhéxllod");
    assert_eq!(ranges(cx), vec![3..7, 9..10]);

    cx.update(|window, cx| {
        state.update(cx, |state, cx| state.set_value("", window, cx));
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(ranges(cx).is_empty());
    state.read_with(cx, |state, _| {
        assert!(state.extras.decoration_layers().is_empty())
    });
}

#[gpui::test]
fn input_decorations_follow_edits_and_render(cx: &mut gpui::TestAppContext) {
    use crate::input::InputExtras as _;

    cx.update(crate::init);
    let (state, cx) = cx.add_window_view(|window, cx| {
        crate::input::InputState::new(window, cx).default_value("héllo world")
    });
    let red = HighlightStyle {
        color: Some(gpui::red()),
        ..Default::default()
    };
    let wavy = HighlightStyle {
        underline: Some(gpui::UnderlineStyle {
            thickness: gpui::px(1.),
            color: Some(gpui::red()),
            wavy: true,
        }),
        ..Default::default()
    };
    let ranges = |cx: &mut gpui::VisualTestContext| {
        state.read_with(cx, |state, _| {
            state
                .decorations()
                .iter()
                .map(|decoration| decoration.range.clone())
                .collect::<Vec<_>>()
        })
    };
    state.update(cx, |state, cx| {
        state.set_decorations(
            vec![
                TextDecoration::new(2..4, red),
                TextDecoration::new(7..12, wavy),
                TextDecoration::new(100..200, red),
            ],
            cx,
        );
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(ranges(cx), vec![1..4, 7..12]);

    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.set_selected_range(0..0, cx);
            state.insert("ab", window, cx);
            state.set_selected_range(5..5, cx);
            state.insert("x", window, cx);
            state.set_selected_range(9..14, cx);
            state.replace("", window, cx);
        })
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(state.read_with(cx, |state, _| state.value()), "abhéxllod");
    assert_eq!(ranges(cx), vec![3..7, 9..10]);

    cx.update(|window, cx| {
        state.update(cx, |state, cx| state.set_value("", window, cx));
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(ranges(cx).is_empty());
    state.read_with(cx, |state, _| {
        assert!(state.extras.decoration_layers().is_empty())
    });
}

#[test]
fn geometric_collections_share_utf8_normalization_and_edit_affinity() {
    let mut collections = DecorationCollections::<RangeDecoration>::default();
    let text = Rope::from("héllo world");
    let first = collections.create(normalize(
        &text,
        vec![
            RangeDecoration::new(2..4),
            RangeDecoration::new(2..1),
            RangeDecoration::new(100..200),
        ],
    ));
    let second = collections.create(normalize(&text, vec![RangeDecoration::new(7..12)]));
    assert_eq!(collections.get(first).unwrap()[0].range(), &(1..4));
    assert_eq!(collections.get(first).unwrap().len(), 1);
    collections.adjust_for_edit(&(1..1), 2);
    assert_eq!(collections.get(first).unwrap()[0].range(), &(3..6));
    collections.adjust_for_edit(&(6..6), 1);
    assert_eq!(collections.get(first).unwrap()[0].range(), &(3..6));
    collections.adjust_for_edit(&(4..4), 2);
    assert_eq!(collections.get(first).unwrap()[0].range(), &(3..8));
    collections.adjust_for_edit(&(3..8), 0);
    assert!(collections.get(first).unwrap().is_empty());
    assert!(!collections.get(second).unwrap().is_empty());
    collections.entries.remove(&first);
    let third = collections.create(vec![]);
    assert_ne!(third, first);
    assert!(!collections.set(first, vec![RangeDecoration::new(0..1)]));
    assert!(collections.get(second).is_some());
}

#[test]
fn gutter_collections_keep_empty_ranges_as_line_boundaries() {
    let mut collections = DecorationCollections::<GutterDecoration>::default();
    let text = Rope::from("one\ntwo\nthree");
    let id = collections.create(normalize(
        &text,
        vec![
            GutterDecoration::new(4..4),
            GutterDecoration::new(8..13),
            GutterDecoration::new(9..8),
            GutterDecoration::new(100..100),
            GutterDecoration::new(100..200),
            GutterDecoration::new(13..13),
        ],
    ));
    let ranges = |collections: &DecorationCollections<GutterDecoration>| {
        collections
            .get(id)
            .unwrap()
            .iter()
            .map(|decoration| decoration.range().clone())
            .collect::<Vec<_>>()
    };
    // Reversed ranges and ranges past the end are dropped; a boundary at the
    // end of the document is kept.
    assert_eq!(ranges(&collections), vec![4..4, 8..13, 13..13]);
    // Text typed at a boundary goes after it.
    collections.adjust_for_edit(&(4..4), 2);
    assert_eq!(ranges(&collections), vec![4..4, 10..15, 15..15]);
    // Deleting the lines a bar covers leaves a boundary where they were.
    collections.adjust_for_edit(&(10..15), 0);
    assert_eq!(ranges(&collections), vec![4..4, 10..10, 10..10]);
    // A replacement covering a boundary moves it to the replacement's start.
    collections.adjust_for_edit(&(2..6), 1);
    assert_eq!(ranges(&collections), vec![2..2, 7..7, 7..7]);
}

#[test]
fn gutter_queries_find_boundaries_inside_the_span() {
    let mut collections = DecorationCollections::<GutterDecoration>::default();
    collections.create(vec![
        GutterDecoration::new(4..4),
        GutterDecoration::new(8..13),
        GutterDecoration::new(13..13),
        GutterDecoration::new(20..20),
    ]);
    let ranges = |query: Range<usize>| {
        collections
            .intersecting(&[query])
            .iter()
            .map(|decoration| decoration.range().clone())
            .collect::<Vec<_>>()
    };
    // A boundary at the span's start is inside it; one at its end is not.
    assert_eq!(ranges(4..13), vec![4..4, 8..13]);
    assert_eq!(ranges(13..21), vec![13..13, 20..20]);
    assert_eq!(ranges(5..8), Vec::<Range<usize>>::new());
}

#[test]
fn gutter_query_keeps_index_order_after_inserting_at_mixed_ranges() {
    let mut collections = DecorationCollections::<GutterDecoration>::default();
    collections.create(vec![
        GutterDecoration::new(4..8),
        GutterDecoration::new(4..8),
        GutterDecoration::new(4..4),
    ]);
    collections.adjust_for_edit(&(4..4), 1);
    let ranges: Vec<_> = collections
        .intersecting(&[4..5])
        .into_iter()
        .map(|decoration| decoration.range().clone())
        .collect();
    assert_eq!(ranges, vec![4..4]);
}

#[test]
fn visible_query_preserves_layers_and_skips_folded_spans() {
    let mut collections = DecorationCollections::<RangeDecoration>::default();
    let first = collections.create(vec![
        RangeDecoration::new(90..100),
        RangeDecoration::new(0..100),
        RangeDecoration::new(40..50), // hidden in a fold
        RangeDecoration::new(0..5),
    ]);
    collections.create(vec![RangeDecoration::new(2..4)]);
    let ranges = |collections: &DecorationCollections<RangeDecoration>| {
        collections
            .intersecting(&[0..5, 90..100])
            .iter()
            .map(|d| d.range().clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ranges(&collections), vec![90..100, 0..100, 0..5, 2..4]);
    collections.adjust_for_edit(&(0..0), 1);
    assert_eq!(ranges(&collections), vec![91..101, 1..101, 1..6, 3..5]);
    collections.set(first, vec![RangeDecoration::new(50..60)]);
    assert_eq!(ranges(&collections), vec![3..5]);
}

#[test]
fn interval_index_culls_large_collections_even_with_a_spanning_range() {
    let mut decorations: Vec<_> = (0..100_000)
        .map(|ix| RangeDecoration::new(ix * 10..ix * 10 + 5))
        .collect();
    decorations.push(RangeDecoration::new(0..1_000_000));
    let index = DecorationIndex::new(&decorations);
    for query in [
        0..1,
        500_000..500_020,
        999_990..1_000_001,
        1_000_000..1_000_010,
    ] {
        let mut matches = Vec::new();
        let visited = index.query(&decorations, 0..decorations.len(), &query, &mut matches);
        matches.sort_unstable();
        let expected: Vec<_> = decorations
            .iter()
            .enumerate()
            .filter_map(|(ix, d)| {
                (d.range.start < query.end && d.range.end > query.start).then_some(ix)
            })
            .collect();
        assert_eq!(matches, expected);
        assert!(visited < 100, "visited {visited} nodes for {query:?}");
    }
}

#[test]
fn interval_index_matches_linear_reference_for_overlaps_and_mutations() {
    let mut collections = DecorationCollections::<RangeDecoration>::default();
    let id = collections.create(
        (0..512)
            .map(|ix| {
                let start = (ix * 37) % 997;
                RangeDecoration::new(start..start + ix % 61 + 1)
            })
            .collect(),
    );
    for edit in [0..0, 300..450, 900..1100] {
        collections.adjust_for_edit(&edit, 3);
        for start in (0..1100).step_by(13) {
            let query = start..start + 17;
            let expected: Vec<_> = collections
                .get(id)
                .unwrap()
                .iter()
                .filter(|d| d.range.start < query.end && d.range.end > query.start)
                .map(|d| d.range.clone())
                .collect();
            let actual: Vec<_> = collections
                .intersecting(&[query])
                .iter()
                .map(|d| d.range.clone())
                .collect();
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn collections_are_independent_and_ranges_are_clipped() {
    let text = Rope::from("héllo");
    let first_style = HighlightStyle {
        font_weight: Some(gpui::FontWeight::BOLD),
        ..Default::default()
    };
    let second_style = HighlightStyle {
        background_color: Some(gpui::red()),
        ..Default::default()
    };
    let mut collections = DecorationCollections::default();

    let first = collections.create(normalize(
        &text,
        vec![TextDecoration::new(2..4, first_style)],
    ));
    let second = collections.create(normalize(
        &text,
        vec![TextDecoration::new(5..100, second_style)],
    ));

    assert_ne!(first, second);
    assert_eq!(
        collections.get(first),
        Some(&[TextDecoration::new(1..4, first_style)][..])
    );
    assert_eq!(
        collections.get(second),
        Some(&[TextDecoration::new(5..6, second_style)][..])
    );

    assert!(collections.set(first, Vec::new()));
    let revision = collections.revision();
    assert!(!collections.set(first, Vec::new()));
    assert_eq!(collections.revision(), revision);
    assert_eq!(collections.get(first), Some(&[][..]));
    assert_eq!(
        collections.get(second),
        Some(&[TextDecoration::new(5..6, second_style)][..])
    );
}

#[test]
fn decoration_ranges_follow_text_edits() {
    let style = HighlightStyle::default();
    let mut collections = DecorationCollections::default();
    let collection = collections.create(vec![TextDecoration::new(2..6, style)]);

    collections.adjust_for_edit(&(0..0), 2);
    assert_eq!(
        collections.get(collection),
        Some(&[TextDecoration::new(4..8, style)][..])
    );

    collections.adjust_for_edit(&(6..6), 2);
    assert_eq!(
        collections.get(collection),
        Some(&[TextDecoration::new(4..10, style)][..])
    );

    collections.adjust_for_edit(&(4..10), 3);
    assert_eq!(
        collections.get(collection),
        Some(&[TextDecoration::new(4..7, style)][..])
    );

    assert_eq!(adjust_range_for_edit(&(2..6), &(2..2), 2), 4..8);
    assert_eq!(adjust_range_for_edit(&(2..6), &(6..6), 2), 2..6);
    assert_eq!(adjust_range_for_edit(&(2..6), &(2..6), 3), 2..5);
}
