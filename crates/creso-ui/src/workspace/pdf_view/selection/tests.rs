use super::*;

/// Two lines: "Hello world" at y 10..20 and "next" at y 30..40, 10 points per character.
fn page() -> Vec<TextChar> {
    let mut chars = Vec::new();
    for (c, x) in "Hello world"
        .chars()
        .zip((0_u8..).map(|i| 10.0 * f32::from(i)))
    {
        chars.push(TextChar {
            c,
            rect: Some([x, 10.0, x + 10.0, 20.0]),
        });
    }
    chars.push(TextChar {
        c: '\n',
        rect: None,
    });
    for (c, x) in "next".chars().zip((0_u8..).map(|i| 10.0 * f32::from(i))) {
        chars.push(TextChar {
            c,
            rect: Some([x, 30.0, x + 10.0, 40.0]),
        });
    }
    chars
}

#[test]
fn hit_testing_picks_the_nearest_side_on_the_same_line() {
    let chars = page();
    assert_eq!(hit_caret(&chars, (2.0, 15.0)), Some(0));
    assert_eq!(hit_caret(&chars, (8.0, 15.0)), Some(1));
    // Far right of the first line ends after "world".
    assert_eq!(hit_caret(&chars, (500.0, 12.0)), Some(11));
    // Below everything: the last line.
    assert_eq!(hit_caret(&chars, (12.0, 100.0)), Some(13));
    assert_eq!(hit_caret(&[], (0.0, 0.0)), None);
}

#[test]
fn double_click_selects_words() {
    let chars = page();
    assert_eq!(word_at(&chars, 2), 0..5);
    assert_eq!(
        word_at(&chars, 5),
        0..5,
        "caret after a word picks that word"
    );
    assert_eq!(word_at(&chars, 8), 6..11);
    assert_eq!(word_at(&chars, 11), 6..11);
    assert_eq!(word_at(&chars, 12), 12..16);
}

#[test]
fn selections_span_pages_in_reading_order() {
    let chars = page();
    let selection = Selection {
        anchor: TextPoint { page: 1, caret: 4 },
        head: TextPoint { page: 0, caret: 6 },
    };
    assert!(!selection.is_empty());
    let ranges = selection.page_ranges(|_| Some(chars.len()));
    assert_eq!(ranges, vec![(0, 6..16), (1, 0..4)]);
    let text = selected_text(&ranges, |_| Some(chars.as_slice()));
    assert_eq!(text, "world\nnext\nHell");
    // Pages without loaded text are skipped.
    let partial = selection.page_ranges(|page| (page == 1).then_some(chars.len()));
    assert_eq!(partial, vec![(1, 0..4)]);
    assert!(Selection::caret(TextPoint { page: 0, caret: 3 }).is_empty());
}

#[test]
fn line_boxes_merge_characters_per_line() {
    let chars = page();
    assert_eq!(
        line_boxes(&chars, 6..16),
        vec![[60.0, 10.0, 110.0, 20.0], [0.0, 30.0, 40.0, 40.0]]
    );
    assert_eq!(line_boxes(&chars, 0..0), Vec::<[f32; 4]>::new());
}

#[test]
fn highlight_quads_follow_the_added_rotation_on_screen() {
    use creso_extensions::paged_api::{PageRotation, PageSize};

    use super::super::layout::page_rect_to_frame;

    let chars = page();
    let quads = line_boxes(&chars, 0..5);
    assert_eq!(quads, vec![[0.0, 10.0, 50.0, 20.0]]);
    let size = PageSize {
        width: 200.0,
        height: 100.0,
    };
    let Some(quad) = quads.first().copied() else {
        return;
    };
    // Quads stay in page points; only drawing applies the rotation and zoom.
    assert_eq!(
        page_rect_to_frame(size, PageRotation::None, 2.0, quad),
        [0.0, 20.0, 100.0, 40.0]
    );
    assert_eq!(
        page_rect_to_frame(size, PageRotation::Clockwise, 1.0, quad),
        [80.0, 0.0, 90.0, 50.0]
    );
    assert_eq!(
        page_rect_to_frame(size, PageRotation::Half, 1.0, quad),
        [150.0, 80.0, 200.0, 90.0]
    );
    assert_eq!(
        page_rect_to_frame(size, PageRotation::CounterClockwise, 1.0, quad),
        [10.0, 150.0, 20.0, 200.0]
    );
}
