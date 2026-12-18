use super::*;
use crate::terminal_panel::urls::TerminalLinkTarget;

const fn overlays(
    cursor_col: Option<usize>,
    selected_cols: Option<(u16, u16)>,
) -> RowOverlays<'static> {
    RowOverlays {
        cursor_col,
        selected_cols,
        url_hits: &[],
        find_hits: &[],
    }
}

#[test]
fn batches_plain_output_but_preserves_cell_overlays() {
    let text = "1000000000000";
    assert!(can_batch_span(text, 0, &overlays(Some(text.len()), None)));
    assert!(!can_batch_span(text, 0, &overlays(Some(4), None)));
    assert!(!can_batch_span(text, 5, &overlays(None, Some((3, 5)))));
    assert!(can_batch_span(text, 6, &overlays(None, Some((3, 5)))));
    assert!(!can_batch_span("序列", 0, &overlays(None, None)));

    let link = [TerminalUrlHit {
        start_col: 4,
        end_col: 8,
        target: TerminalLinkTarget::Url(String::from("https://example.com")),
    }];
    let with_link = RowOverlays {
        url_hits: &link,
        ..overlays(None, None)
    };
    assert!(!can_batch_span(text, 0, &with_link));
}

#[test]
fn find_matches_split_a_batched_span_only_where_they_overlap() {
    let text = "hello world";
    let hits = [(6, 11, true)];
    let with_hits = RowOverlays {
        find_hits: &hits,
        ..overlays(None, None)
    };
    assert!(!can_batch_span(text, 0, &with_hits));
    // The span ends where the match starts, or starts where it ends.
    assert!(can_batch_span("hello ", 0, &with_hits));
    assert!(can_batch_span("!!", 11, &with_hits));
    // A match that runs to the end of the row.
    let to_end = [(3, usize::MAX, false)];
    let wrapped = RowOverlays {
        find_hits: &to_end,
        ..overlays(None, None)
    };
    assert!(!can_batch_span("abcdef", 0, &wrapped));
    assert!(can_batch_span("abc", 0, &wrapped));
}

#[test]
fn a_wide_cell_takes_every_overlay_that_touches_either_column() {
    let link = [TerminalUrlHit {
        start_col: 3,
        end_col: 6,
        target: TerminalLinkTarget::Url(String::from("https://example.com")),
    }];
    let hits = [(5, 7, false)];
    let all = RowOverlays {
        cursor_col: Some(5),
        selected_cols: Some((0, 4)),
        url_hits: &link,
        find_hits: &hits,
    };
    // A wide glyph on columns 4-5: the cursor, selection, link, and match all reach it.
    assert_eq!(
        cell_overlay(&(4..6), &all),
        CellOverlay {
            is_cursor: true,
            is_selected: true,
            is_url: true,
            find_hit: Some(false),
        }
    );
    // A wide glyph on columns 1-2 only lies in the selection.
    assert_eq!(
        cell_overlay(&(1..3), &all),
        CellOverlay {
            is_selected: true,
            ..CellOverlay::default()
        }
    );
    // Columns 7-8: the match ends before column 7 (exclusive end), the link at column 6.
    assert_eq!(cell_overlay(&(7..9), &all), CellOverlay::default());
}
