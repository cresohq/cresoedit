use proptest::prelude::*;

use super::{
    NAV_FAR_JUMP_LINES, NAV_HISTORY_CAPACITY, NAV_MERGE_LINES, NavHistory, NavLocation, is_far_jump,
};

fn at(path: &str, line: u32) -> NavLocation {
    NavLocation::new(path, line, 0)
}

fn back_lines(history: &NavHistory) -> Vec<(String, u32)> {
    history
        .back_entries()
        .map(|loc| (loc.path.display().to_string(), loc.line))
        .collect()
}

#[test]
fn back_returns_to_the_origin_and_forward_undoes_it() {
    let mut history = NavHistory::new();
    history.record(at("a.rs", 10));
    assert_eq!(history.back(Some(at("b.rs", 40))), Some(at("a.rs", 10)));
    assert_eq!(history.back(Some(at("a.rs", 10))), None);
    assert_eq!(history.forward(Some(at("a.rs", 10))), Some(at("b.rs", 40)));
    assert_eq!(history.forward(Some(at("b.rs", 40))), None);
    assert_eq!(history.back(Some(at("b.rs", 40))), Some(at("a.rs", 10)));
}

#[test]
fn back_walks_through_several_jumps_in_order() {
    let mut history = NavHistory::new();
    history.record(at("a.rs", 1));
    history.record(at("b.rs", 2));
    history.record(at("c.rs", 3));
    assert_eq!(history.back(Some(at("d.rs", 4))), Some(at("c.rs", 3)));
    assert_eq!(history.back(Some(at("c.rs", 3))), Some(at("b.rs", 2)));
    assert_eq!(history.back(Some(at("b.rs", 2))), Some(at("a.rs", 1)));
    assert_eq!(history.forward(Some(at("a.rs", 1))), Some(at("b.rs", 2)));
    assert_eq!(history.forward(Some(at("b.rs", 2))), Some(at("c.rs", 3)));
    assert_eq!(history.forward(Some(at("c.rs", 3))), Some(at("d.rs", 4)));
}

#[test]
fn a_new_jump_after_going_back_drops_the_forward_entries() {
    let mut history = NavHistory::new();
    history.record(at("a.rs", 1));
    history.record(at("b.rs", 2));
    assert_eq!(history.back(Some(at("c.rs", 3))), Some(at("b.rs", 2)));
    assert_eq!(history.forward_entries().count(), 1);
    history.record(at("b.rs", 2));
    assert_eq!(history.forward_entries().count(), 0);
    assert_eq!(history.forward(Some(at("e.rs", 9))), None);
}

#[test]
fn nearby_places_in_the_same_file_merge_into_the_latest() {
    let mut history = NavHistory::new();
    history.record(at("a.rs", 20));
    history.record(at("a.rs", 20 + NAV_MERGE_LINES));
    assert_eq!(
        back_lines(&history),
        vec![(String::from("a.rs"), 20 + NAV_MERGE_LINES)]
    );
    // One line further is a new entry; another file always is.
    history.record(at("a.rs", 20 + 2 * NAV_MERGE_LINES + 1));
    history.record(at("b.rs", 20 + 2 * NAV_MERGE_LINES + 1));
    assert_eq!(history.back_entries().count(), 3);
}

#[test]
fn back_skips_entries_on_the_current_line() {
    let mut history = NavHistory::new();
    history.record(at("a.rs", 1));
    history.record(at("b.rs", 7));
    assert_eq!(history.back(Some(at("b.rs", 7))), Some(at("a.rs", 1)));
}

#[test]
fn going_forward_merges_the_place_left_with_a_nearby_entry() {
    let mut history = NavHistory::new();
    history.record(at("a.rs", 1));
    history.record(at("b.rs", 2));
    assert_eq!(history.back(Some(at("c.rs", 3))), Some(at("b.rs", 2)));
    // The caret moved on to a.rs:4, next to the remaining back entry, before going forward.
    assert_eq!(history.forward(Some(at("a.rs", 4))), Some(at("c.rs", 3)));
    assert_eq!(back_lines(&history), vec![(String::from("a.rs"), 4)]);
}

#[test]
fn back_without_an_editor_still_goes_back() {
    let mut history = NavHistory::new();
    history.record(at("a.rs", 1));
    assert_eq!(history.back(None), Some(at("a.rs", 1)));
    assert_eq!(history.forward_entries().count(), 0);
}

#[test]
fn the_history_keeps_the_newest_entries_up_to_its_capacity() {
    let mut history = NavHistory::new();
    let lines = u32::try_from(NAV_HISTORY_CAPACITY + 20).unwrap_or(u32::MAX);
    for line in 0..lines {
        history.record(at("a.rs", line * 100));
    }
    assert_eq!(history.back_entries().count(), NAV_HISTORY_CAPACITY);
    assert_eq!(history.back_entries().next(), Some(&at("a.rs", 2000)));
}

#[test]
fn far_jumps_start_at_the_threshold() {
    assert!(!is_far_jump(50, 50 + NAV_FAR_JUMP_LINES - 1));
    assert!(is_far_jump(50, 50 + NAV_FAR_JUMP_LINES));
    assert!(is_far_jump(50 + NAV_FAR_JUMP_LINES, 50));
}

fn location() -> impl Strategy<Value = NavLocation> {
    (0..3_u8, 0..200_u32).prop_map(|(file, line)| at(&format!("{file}.rs"), line))
}

proptest! {
    #[test]
    fn going_back_then_forward_returns_to_the_start(
        origins in proptest::collection::vec(location(), 0..300),
        current in location(),
    ) {
        let mut history = NavHistory::new();
        for origin in origins {
            history.record(origin);
        }
        prop_assert!(history.back_entries().count() <= NAV_HISTORY_CAPACITY);
        let mut here = current.clone();
        let mut steps = 0;
        while let Some(previous) = history.back(Some(here.clone())) {
            prop_assert!(!previous.is_same_line(&here));
            here = previous;
            steps += 1;
        }
        for _ in 0..steps {
            let Some(next) = history.forward(Some(here.clone())) else {
                return Err(TestCaseError::fail("forward ran out early"));
            };
            here = next;
        }
        prop_assert_eq!(here, current);
        prop_assert!(history.forward_entries().count() <= NAV_HISTORY_CAPACITY);
    }
}
