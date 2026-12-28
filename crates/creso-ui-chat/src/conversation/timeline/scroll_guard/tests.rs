use std::time::{Duration, Instant};

use creso_kit::px;

use super::{HOLD_LIMIT, HoldState};

/// A guard whose last layout had a row that was not ready.
fn unready() -> HoldState {
    let mut state = HoldState::default();
    state.note_unready();
    assert_eq!(state.finish_layout(), None);
    state
}

#[test]
fn steps_pass_while_every_row_is_ready() {
    let mut state = HoldState::default();
    assert_eq!(state.finish_layout(), None);
    assert!(!state.hold(px(100.0), Instant::now()));
    assert_eq!(state.finish_layout(), None);
}

#[test]
fn held_steps_add_up_and_scroll_once_the_rows_are_ready() {
    let now = Instant::now();
    let mut state = unready();
    assert!(state.hold(px(100.0), now));
    assert!(state.hold(px(50.0), now + Duration::from_millis(16)));
    // Horizontal-only steps carry no vertical distance and are never held.
    assert!(!state.hold(px(0.0), now));

    // Still parsing: nothing is scrolled yet.
    state.note_unready();
    assert_eq!(state.finish_layout(), None);
    assert!(state.hold(px(-30.0), now + Duration::from_millis(32)));

    // The rows measured their real heights: everything held scrolls in one step.
    assert_eq!(state.finish_layout(), Some(px(120.0)));
    assert!(!state.hold(px(100.0), now + Duration::from_millis(48)));
    assert_eq!(state.finish_layout(), None);
}

#[test]
fn holding_gives_up_after_the_limit_until_every_row_is_ready() {
    let now = Instant::now();
    let mut state = unready();
    assert!(state.hold(px(100.0), now));
    assert!(!state.hold(px(40.0), now + HOLD_LIMIT));

    // The held distance scrolls although the row still waits, and later steps pass.
    state.note_unready();
    assert_eq!(state.finish_layout(), Some(px(100.0)));
    assert!(!state.hold(px(40.0), now + HOLD_LIMIT * 2));
    state.note_unready();
    assert_eq!(state.finish_layout(), None);
    assert!(!state.hold(px(40.0), now + HOLD_LIMIT * 3));

    // Once a layout has every row ready, the next row that waits holds steps again.
    assert_eq!(state.finish_layout(), None);
    state.note_unready();
    assert_eq!(state.finish_layout(), None);
    assert!(state.hold(px(10.0), now + HOLD_LIMIT * 4));
}
