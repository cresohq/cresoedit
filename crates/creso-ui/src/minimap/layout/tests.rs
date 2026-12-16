use proptest::prelude::*;

use super::{MAX_ROW_HEIGHT, MinimapLayout, Span, grab_offset, merge_spans, scroll_for_top_row};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn short_files_use_the_tallest_row_and_long_files_scale_to_fit() {
    let short = MinimapLayout::new(10, 500.0);
    assert!(close(short.row_height, MAX_ROW_HEIGHT));
    assert!(close(short.content_height, 20.0));

    let long = MinimapLayout::new(1_000, 500.0);
    assert!(close(long.row_height, 0.5));
    assert!(close(long.content_height, 500.0));
    assert!(close(long.line_y(400), 200.0));
}

#[test]
fn empty_or_degenerate_sizes_stay_finite() {
    let empty = MinimapLayout::new(0, 300.0);
    assert_eq!(empty.line_count, 1);
    let collapsed = MinimapLayout::new(50, f32::NAN);
    assert!(close(collapsed.row_height, 0.0));
    assert!((collapsed.line_at(40.0)).abs() < f64::EPSILON);
}

#[test]
fn clicks_map_back_to_lines_and_clamp_to_the_file() {
    let layout = MinimapLayout::new(1_000, 500.0);
    assert!((layout.line_at(250.0) - 500.0).abs() < 1e-6);
    assert!((layout.line_at(-10.0)).abs() < f64::EPSILON);
    assert!((layout.line_at(10_000.0) - 999.0).abs() < 1e-6);
}

#[test]
fn viewport_follows_visible_lines_and_stays_inside_the_content() {
    let layout = MinimapLayout::new(1_000, 500.0);
    let middle = layout.viewport(100.0, 140.0);
    assert!(close(middle.top, 50.0));
    assert!(close(middle.height, 20.0));

    // Scrolled past the end: the rectangle sticks to the bottom.
    let end = layout.viewport(990.0, 1_030.0);
    assert!(close(end.bottom(), 500.0));

    // Few visible lines in a huge file still give a grabbable rectangle.
    let tiny = MinimapLayout::new(100_000, 500.0).viewport(10.0, 12.0);
    assert!(close(tiny.height, 6.0));
}

#[test]
fn markers_cover_their_lines_with_a_minimum_height() {
    let layout = MinimapLayout::new(10, 500.0);
    let block = layout.marker(2, 4);
    assert!(close(block.top, 4.0) && close(block.height, 6.0));

    let dense = MinimapLayout::new(10_000, 500.0).marker(5_000, 5_000);
    assert!(close(dense.top, 250.0) && close(dense.height, 2.0));
}

#[test]
fn merging_joins_overlapping_and_touching_markers() {
    let spans = vec![
        Span {
            top: 10.0,
            height: 2.0,
        },
        Span {
            top: 0.0,
            height: 4.0,
        },
        Span {
            top: 4.2,
            height: 1.0,
        },
        Span {
            top: 11.0,
            height: 5.0,
        },
    ];
    let merged = merge_spans(spans);
    assert_eq!(
        merged,
        vec![
            Span {
                top: 0.0,
                height: 5.2
            },
            Span {
                top: 10.0,
                height: 6.0
            },
        ]
    );
}

#[test]
fn presses_inside_the_viewport_keep_their_grab_point() {
    let viewport = Span {
        top: 100.0,
        height: 40.0,
    };
    let layout = MinimapLayout::new(10_000, 500.0);
    let clamped = layout.viewport(9975.0, 10000.0);
    let grab = grab_offset(clamped, 497.0, layout.line_y(9975));
    let drag = super::Drag {
        grab,
        origin: Some((497.0, -159_600.5)),
    };
    assert_eq!(drag.original_scroll(497.0), Some(-159_600.5));
    assert_eq!(drag.original_scroll(496.0), None);
    assert!((layout.line_at(497.0 - grab) - 9975.0).abs() < 0.001);
    assert!((layout.line_at(496.0 - grab) - 9955.0).abs() < 0.001);
    assert!(close(grab_offset(viewport, 110.0, viewport.top), 10.0));
    assert!(close(grab_offset(viewport, 300.0, viewport.top), 20.0));
}

#[test]
fn scroll_offsets_are_never_positive() {
    assert!((scroll_for_top_row(10.0, 20.0) + 200.0).abs() < f64::EPSILON);
    assert!(scroll_for_top_row(-3.0, 20.0).abs() < f64::EPSILON);
    assert!(scroll_for_top_row(f64::NAN, 20.0).abs() < f64::EPSILON);
}

proptest! {
    #[test]
    fn line_positions_round_trip(lines in 1usize..50_000, height in 50.0f32..3_000.0, pick in 0.0f64..1.0) {
        let layout = MinimapLayout::new(lines, height);
        prop_assert!(layout.content_height <= height + 1e-3);
        let line = num_traits::ToPrimitive::to_usize(&(pick * (num_traits::ToPrimitive::to_f64(&lines).unwrap_or(1.0) - 1.0)).floor()).unwrap_or(0);
        let back = layout.line_at(layout.line_y(line) + layout.row_height / 2.0);
        prop_assert!((back.floor() - num_traits::ToPrimitive::to_f64(&line).unwrap_or(0.0)).abs() < 1.0 + 1e-6);
    }

    #[test]
    fn viewport_is_always_inside_the_content(lines in 1usize..20_000, first in 0.0f64..30_000.0, visible in 0.0f64..200.0) {
        let layout = MinimapLayout::new(lines, 800.0);
        let viewport = layout.viewport(first, first + visible);
        prop_assert!(viewport.top >= 0.0);
        prop_assert!(viewport.bottom() <= layout.content_height.max(6.0) + 1e-2);
    }
}
