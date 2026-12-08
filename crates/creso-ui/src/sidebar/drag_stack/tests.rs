use std::path::{Path, PathBuf};

use super::{
    CURSOR_INSET_X, CardPlacement, CardSource, DragOrigin, MAX_STACK_CARDS, Offset, STACK_STEP,
    badge_text, card_offset, place_cards, stack_anchor, stack_entries,
};

const ROW: f32 = 26.0;
const INSET: f32 = 9.0;
const CARD_HEIGHT: f32 = 26.0;

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|name| PathBuf::from("/p").join(name))
        .collect()
}

/// Grabbed row 5 at y 200 in a list showing y 100..300 (rows 1 to 8 visible, partly 1 and 8).
const fn origin() -> DragOrigin {
    DragOrigin {
        grabbed_row: 5,
        grabbed_top: 200.0,
        row_height: ROW,
        viewport_top: 100.0,
        viewport_bottom: 300.0,
    }
}

const fn card(row: Option<usize>, content_x: f32) -> CardSource {
    CardSource { row, content_x }
}

fn place(cards: &[CardSource]) -> Vec<CardPlacement> {
    place_cards(
        &origin(),
        Offset::new(60.0, 13.0),
        CARD_HEIGHT,
        INSET,
        cards,
    )
}

fn starts(cards: &[CardSource]) -> Vec<Offset> {
    place(cards)
        .iter()
        .map(|placement| placement.start)
        .collect()
}

#[test]
fn one_entry_is_one_card_without_badge() {
    let dragged = paths(&["a.rs"]);
    assert_eq!(stack_entries(&dragged, Path::new("/p/a.rs")), vec![0]);
    assert_eq!(badge_text(1), None);
}

#[test]
fn grabbed_entry_is_on_top_of_two() {
    let dragged = paths(&["a.rs", "b.rs"]);
    assert_eq!(stack_entries(&dragged, Path::new("/p/b.rs")), vec![1, 0]);
    assert_eq!(badge_text(2), None);
}

#[test]
fn three_entries_are_three_cards_without_badge() {
    let dragged = paths(&["a.rs", "b.rs", "c.rs"]);
    assert_eq!(stack_entries(&dragged, Path::new("/p/b.rs")), vec![1, 0, 2]);
    assert_eq!(badge_text(3), None);
}

#[test]
fn more_than_three_entries_cap_the_cards_and_show_the_count() {
    let dragged = paths(&[
        "a.rs", "b.rs", "c.rs", "d.rs", "e.rs", "f.rs", "g.rs", "h.rs", "i.rs", "j.rs", "k.rs",
        "l.rs",
    ]);
    let cards = stack_entries(&dragged, Path::new("/p/h.rs"));
    assert_eq!(cards, vec![7, 0, 1]);
    assert_eq!(cards.len(), MAX_STACK_CARDS);
    assert_eq!(badge_text(dragged.len()).as_deref(), Some("12"));
    assert_eq!(badge_text(4).as_deref(), Some("4"));
}

#[test]
fn grabbed_entry_not_in_the_drag_puts_the_first_entry_on_top() {
    let dragged = paths(&["a.rs", "b.rs", "c.rs", "d.rs"]);
    assert_eq!(
        stack_entries(&dragged, Path::new("/p/zzz.rs")),
        vec![0, 1, 2]
    );
    assert_eq!(
        stack_entries(&[], Path::new("/p/a.rs")),
        Vec::<usize>::new()
    );
}

#[test]
fn cards_behind_step_down_and_right() {
    assert_eq!(card_offset(0), Offset::new(0.0, 0.0));
    assert_eq!(card_offset(1), Offset::new(STACK_STEP, STACK_STEP));
    assert_eq!(
        card_offset(2),
        Offset::new(2.0 * STACK_STEP, 2.0 * STACK_STEP)
    );
}

#[test]
fn stack_rests_under_the_cursor() {
    let anchor = stack_anchor(Offset::new(60.0, 13.0), CARD_HEIGHT);
    assert_eq!(anchor, Offset::new(60.0 - CURSOR_INSET_X, 0.0));
}

#[test]
fn visible_rows_start_at_their_row_positions() {
    let cards = [card(Some(5), 20.0), card(Some(3), 34.0), card(Some(7), 6.0)];
    assert_eq!(
        starts(&cards),
        vec![
            Offset::new(20.0 - INSET, 0.0),
            Offset::new(34.0 - INSET, -2.0 * ROW),
            Offset::new(6.0 - INSET, 2.0 * ROW),
        ]
    );
    let anchor = stack_anchor(Offset::new(60.0, 13.0), CARD_HEIGHT);
    for (depth, placement) in place(&cards).iter().enumerate() {
        let step = card_offset(depth);
        assert_eq!(
            placement.end,
            Offset::new(anchor.x + step.x, anchor.y + step.y)
        );
    }
}

#[test]
fn partly_visible_rows_count_as_visible() {
    // Row 1 spans y 96..122 and row 8 spans y 278..304: both overlap 100..300.
    let starts = starts(&[
        card(Some(5), 20.0),
        card(Some(1), 20.0),
        card(Some(8), 20.0),
    ]);
    let ys: Vec<f32> = starts.iter().map(|start| start.y).collect();
    assert_eq!(ys, vec![0.0, -4.0 * ROW, 3.0 * ROW]);
}

#[test]
fn rows_out_of_view_start_at_the_top_card() {
    // Row 0 ends at y 96 (above the list); row 9 starts at y 304 (below it); row 40 is far off.
    let starts = starts(&[
        card(Some(5), 20.0),
        card(Some(0), 34.0),
        card(Some(9), 6.0),
        card(Some(40), 6.0),
    ]);
    assert_eq!(starts, vec![Offset::new(20.0 - INSET, 0.0); 4]);
}

#[test]
fn entries_without_rows_start_at_the_top_card() {
    let starts_with_top = starts(&[card(Some(5), 20.0), card(None, 34.0)]);
    assert_eq!(starts_with_top, vec![Offset::new(20.0 - INSET, 0.0); 2]);
    assert_eq!(starts(&[card(None, 34.0)]), vec![Offset::default()]);
}

#[test]
fn lerp_moves_from_start_to_end() {
    let from = Offset::new(0.0, -52.0);
    let to = Offset::new(46.0, 0.0);
    assert_eq!(from.lerp(to, 0.0), from);
    assert_eq!(from.lerp(to, 1.0), to);
    assert_eq!(from.lerp(to, 0.5), Offset::new(23.0, -26.0));
}

#[test]
fn an_empty_viewport_starts_every_row_at_its_position() {
    let origin = DragOrigin {
        viewport_top: 0.0,
        viewport_bottom: 0.0,
        ..origin()
    };
    let placed = place_cards(
        &origin,
        Offset::new(60.0, 13.0),
        CARD_HEIGHT,
        INSET,
        &[card(Some(5), 20.0), card(Some(0), 20.0)],
    );
    let ys: Vec<f32> = placed.iter().map(|placement| placement.start.y).collect();
    assert_eq!(ys, vec![0.0, -5.0 * ROW]);
}
