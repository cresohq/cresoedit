use super::RailSelection;

const ORDER: [&str; 5] = ["a", "b", "c", "d", "e"];

fn selected(selection: &RailSelection) -> Vec<&'static str> {
    ORDER
        .iter()
        .copied()
        .filter(|id| selection.contains(id))
        .collect()
}

#[test]
fn shift_click_selects_forwards_from_the_anchor() {
    let mut selection = RailSelection::default();
    selection.select_only("b");
    selection.select_range(&ORDER, "d");
    assert_eq!(selected(&selection), ["b", "c", "d"]);
}

#[test]
fn shift_click_selects_backwards_and_keeps_the_anchor() {
    let mut selection = RailSelection::default();
    selection.select_only("d");
    selection.select_range(&ORDER, "a");
    assert_eq!(selected(&selection), ["a", "b", "c", "d"]);
    // A second Shift-click ranges from the same anchor again.
    selection.select_range(&ORDER, "e");
    assert_eq!(selected(&selection), ["d", "e"]);
}

#[test]
fn shift_click_without_an_anchor_selects_only_the_target() {
    let mut selection = RailSelection::default();
    selection.select_range(&ORDER, "c");
    assert_eq!(selected(&selection), ["c"]);
    // The target became the anchor.
    selection.select_range(&ORDER, "e");
    assert_eq!(selected(&selection), ["c", "d", "e"]);
}

#[test]
fn shift_click_with_an_anchor_that_left_the_list_starts_over() {
    let mut selection = RailSelection::default();
    selection.select_only("gone");
    selection.select_range(&ORDER, "b");
    assert_eq!(selected(&selection), ["b"]);
    selection.select_range(&ORDER, "c");
    assert_eq!(selected(&selection), ["b", "c"]);
}

#[test]
fn cmd_click_toggles_one_chat_and_moves_the_anchor() {
    let mut selection = RailSelection::default();
    selection.select_only("a");
    selection.toggle("c");
    assert_eq!(selected(&selection), ["a", "c"]);
    // The toggled chat is the anchor of the next range.
    selection.select_range(&ORDER, "e");
    assert_eq!(selected(&selection), ["c", "d", "e"]);
    selection.toggle("d");
    assert_eq!(selected(&selection), ["c", "e"]);
}

#[test]
fn plain_click_resets_the_selection() {
    let mut selection = RailSelection::default();
    selection.select_only("a");
    selection.select_range(&ORDER, "c");
    selection.select_only("e");
    assert_eq!(selected(&selection), ["e"]);
}

#[test]
fn marks_show_only_for_two_or_more_listed_chats() {
    let mut selection = RailSelection::default();
    assert!(!selection.shows_marks(ORDER));
    selection.select_only("b");
    assert!(!selection.shows_marks(ORDER));
    selection.toggle("gone");
    assert!(!selection.shows_marks(ORDER));
    selection.toggle("d");
    assert!(selection.shows_marks(ORDER));
}

#[test]
fn archive_on_a_selected_row_targets_the_whole_selection_in_rail_order() {
    let mut selection = RailSelection::default();
    selection.select_only("d");
    selection.toggle("a");
    selection.toggle("c");
    assert_eq!(selection.action_targets(&ORDER, "c"), ["a", "c", "d"]);
}

#[test]
fn archive_on_a_row_outside_the_selection_targets_only_that_row() {
    let mut selection = RailSelection::default();
    selection.select_only("a");
    selection.select_range(&ORDER, "c");
    assert_eq!(selection.action_targets(&ORDER, "e"), ["e"]);
    assert_eq!(RailSelection::default().action_targets(&ORDER, "b"), ["b"]);
}

#[test]
fn stale_ids_never_become_targets() {
    let mut selection = RailSelection::default();
    selection.select_only("a");
    selection.toggle("gone");
    selection.toggle("b");
    assert_eq!(selection.action_targets(&ORDER, "b"), ["a", "b"]);
}

#[test]
fn retain_listed_drops_chats_and_anchor_that_left_the_list() {
    let mut selection = RailSelection::default();
    selection.select_only("a");
    selection.select_range(&ORDER, "c");
    selection.retain_listed(&["b", "c", "d"]);
    assert_eq!(selected(&selection), ["b", "c"]);
    // The anchor "a" is gone, so the next Shift-click starts over.
    selection.select_range(&ORDER, "d");
    assert_eq!(selected(&selection), ["d"]);
}

#[test]
fn clear_forgets_selection_and_anchor() {
    let mut selection = RailSelection::default();
    selection.select_only("a");
    selection.toggle("b");
    selection.clear();
    assert_eq!(selected(&selection), Vec::<&str>::new());
    selection.select_range(&ORDER, "c");
    assert_eq!(selected(&selection), ["c"]);
}
