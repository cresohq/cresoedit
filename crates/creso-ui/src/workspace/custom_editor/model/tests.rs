use creso_extensions::editors::{Cell, CellText, Changed, Row, Selection};

use super::{Move, PAGE, RowCache, navigate, selected};

#[test]
fn layout_updates_preserve_unchanged_rows_but_reloads_and_resizes_invalidate_them() {
    use creso_extensions::editors::{Effect, Layout};
    let current = Layout {
        rows: 4,
        ..Layout::default()
    };
    let mut effect = Effect {
        layout: Some(Layout {
            status: Some("Confirm reload".into()),
            ..current.clone()
        }),
        ..Effect::default()
    };
    assert_eq!(super::changed_rows(&current, &effect), Changed::Nothing);
    effect.changed = Changed::All;
    assert_eq!(super::changed_rows(&current, &effect), Changed::All);
    effect.changed = Changed::Nothing;
    effect.layout = Some(Layout::default());
    assert_eq!(super::changed_rows(&current, &effect), Changed::All);
}

fn rows(count: u64, tag: &str) -> Vec<Row> {
    (0..count)
        .map(|index| Row {
            header: None,
            cells: vec![CellText::plain(format!("{tag}{index}"))],
        })
        .collect()
}

fn text(cache: &RowCache, index: u64) -> Option<String> {
    cache
        .row(index)
        .and_then(|row| row.cells.first())
        .map(|cell| cell.text.clone())
}

#[test]
fn only_current_rows_can_prefill_edit_prompts() {
    let mut cache = RowCache::default();
    assert!(!cache.current(2));
    cache.insert(0, cache.revision(), rows(PAGE, "old"));
    cache.invalidate(Changed::Rows { start: 2, count: 1 });
    assert!(cache.current(1));
    assert!(!cache.current(2));
    cache.patch(2, cache.revision(), rows(1, "new"));
    assert!(cache.current(2));
}

#[test]
fn fetches_visible_pages_and_one_around_them_once() {
    let mut cache = RowCache::default();
    assert_eq!(cache.missing(0..30, 1000), vec![0, 1]);
    assert_eq!(
        cache.missing(0..30, 1000),
        Vec::<u64>::new(),
        "already requested"
    );
    assert_eq!(cache.missing(200..230, 1000), vec![2, 3, 4]);
    assert_eq!(cache.missing(0..10, 0), Vec::<u64>::new());
    // Never past the last page.
    let mut short = RowCache::default();
    assert_eq!(short.missing(0..30, 10), vec![0]);
}

#[test]
fn stale_answers_are_dropped_after_a_change() {
    let mut cache = RowCache::default();
    cache.missing(0..10, 1000);
    let revision = cache.revision();
    assert!(cache.insert(0, revision, rows(PAGE, "a")));
    assert_eq!(text(&cache, 3).as_deref(), Some("a3"));
    // A large change drops the pages.
    assert_eq!(
        cache.invalidate(Changed::Rows {
            start: 0,
            count: 200
        }),
        vec![]
    );
    assert_eq!(text(&cache, 3), None);
    // An answer requested before the change does not come back.
    assert!(!cache.insert(0, revision, rows(PAGE, "old")));
    assert_eq!(cache.missing(0..10, 1000), vec![0, 1]);
    assert_eq!(cache.invalidate(Changed::Nothing), vec![]);
}

#[test]
fn small_changes_refetch_only_their_rows() {
    let mut cache = RowCache::default();
    cache.missing(0..10, 1000);
    assert!(cache.insert(0, cache.revision(), rows(PAGE, "a")));
    let refetch = cache.invalidate(Changed::Rows { start: 3, count: 2 });
    assert_eq!(refetch, vec![3..5]);
    // The old rows stay on screen until the new ones arrive.
    assert_eq!(text(&cache, 3).as_deref(), Some("a3"));
    let first = cache.revision();
    // A second change before the answer: both are asked for again, the first answer is late.
    assert_eq!(
        cache.invalidate(Changed::Rows { start: 9, count: 1 }),
        vec![3..5, 9..10]
    );
    assert!(!cache.patch(3, first, rows(2, "late")));
    assert!(cache.patch(3, cache.revision(), rows(2, "b")));
    assert_eq!(text(&cache, 4).as_deref(), Some("b1"));
    assert_eq!(text(&cache, 5).as_deref(), Some("a5"));
    // Only row 9 is still waiting.
    assert_eq!(
        cache.invalidate(Changed::Rows {
            start: 70,
            count: 1
        }),
        vec![9..10]
    );
}

#[test]
fn scattered_changes_drop_their_pages() {
    let mut cache = RowCache::default();
    cache.missing(0..10, 1000);
    assert!(cache.insert(0, cache.revision(), rows(PAGE, "a")));
    for row in [1, 10, 20, 30] {
        cache.invalidate(Changed::Rows {
            start: row,
            count: 1,
        });
    }
    assert_eq!(
        cache.invalidate(Changed::Rows {
            start: 40,
            count: 1
        }),
        vec![]
    );
    assert_eq!(text(&cache, 1), None);
    assert_eq!(cache.missing(0..10, 1000), vec![0, 1]);
}

#[test]
fn a_failed_page_can_be_requested_again() {
    let mut cache = RowCache::default();
    cache.missing(0..10, 100);
    cache.failed(0, cache.revision());
    assert_eq!(cache.missing(0..10, 100), vec![0]);
}

#[test]
fn far_pages_are_evicted() {
    let mut cache = RowCache::default();
    for page in 0..60 {
        cache.missing(page * PAGE..page * PAGE + 1, 100_000);
        cache.insert(page, cache.revision(), rows(PAGE, "p"));
    }
    cache.missing(59 * PAGE..59 * PAGE + 1, 100_000);
    assert!(text(&cache, 59 * PAGE).is_some());
    assert!(text(&cache, 0).is_none(), "the farthest page went first");
}

#[test]
fn keys_move_and_extend_within_the_grid() {
    let start = Selection {
        cursor: Cell { row: 5, column: 1 },
        anchor: None,
    };
    let moved = navigate(start, Move::Right, false, 10, 3, 4);
    assert_eq!(moved.cursor, Cell { row: 5, column: 2 });
    let clamped = navigate(moved, Move::Right, false, 10, 3, 4);
    assert_eq!(clamped.cursor.column, 2);
    let down = navigate(start, Move::PageDown, true, 10, 3, 4);
    assert_eq!(down.cursor, Cell { row: 9, column: 1 });
    assert_eq!(down.anchor, Some(Cell { row: 5, column: 1 }));
    let end = navigate(start, Move::End { document: true }, false, 10, 3, 4);
    assert_eq!(end.cursor, Cell { row: 9, column: 2 });
    assert_eq!(end.anchor, None);
    let home = navigate(start, Move::Home { document: false }, false, 10, 3, 4);
    assert_eq!(home.cursor, Cell { row: 5, column: 0 });
    assert_eq!(Move::from_key("a", false), None);
}

#[test]
fn selection_is_the_rectangle_between_anchor_and_cursor() {
    let selection = Selection {
        cursor: Cell { row: 1, column: 0 },
        anchor: Some(Cell { row: 3, column: 2 }),
    };
    assert!(selected(&selection, Cell { row: 2, column: 1 }));
    assert!(!selected(&selection, Cell { row: 4, column: 1 }));
    assert!(!selected(
        &Selection {
            cursor: Cell { row: 2, column: 1 },
            anchor: None
        },
        Cell { row: 2, column: 1 }
    ));
}
