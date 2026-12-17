use super::{
    PromptListItem, PromptListSlot, prompt_list_item, prompt_list_len, prompt_list_slots,
    reveal_scroll_top, visible_positions,
};
use crate::workspace::sidebar::InlinePromptPlacement;

const fn create_at(index: usize) -> InlinePromptPlacement {
    InlinePromptPlacement {
        index,
        depth: 0,
        replaces_row: false,
    }
}

const fn rename_at(index: usize) -> InlinePromptPlacement {
    InlinePromptPlacement {
        index,
        depth: 0,
        replaces_row: true,
    }
}

#[test]
fn a_create_row_shifts_the_rows_below_it() {
    let placement = create_at(2);
    assert_eq!(prompt_list_len(5, placement), 6);
    let items: Vec<_> = (0..6).map(|p| prompt_list_item(p, placement)).collect();
    assert_eq!(
        items,
        vec![
            PromptListItem::Row(0),
            PromptListItem::Row(1),
            PromptListItem::Prompt { replaces: None },
            PromptListItem::Row(2),
            PromptListItem::Row(3),
            PromptListItem::Row(4),
        ]
    );
}

#[test]
fn a_rename_replaces_its_row_in_place() {
    let placement = rename_at(1);
    assert_eq!(prompt_list_len(3, placement), 3);
    let items: Vec<_> = (0..3).map(|p| prompt_list_item(p, placement)).collect();
    assert_eq!(
        items,
        vec![
            PromptListItem::Row(0),
            PromptListItem::Prompt { replaces: Some(1) },
            PromptListItem::Row(2),
        ]
    );
}

#[test]
fn only_rows_near_the_viewport_are_built() {
    // 10 px rows, scrolled to row 100, 40 rows tall, plus 8 rows of overscan each side.
    assert_eq!(visible_positions(10_000, 10.0, 1000.0, 400.0), 92..149);
    assert_eq!(visible_positions(10_000, 10.0, 0.0, 400.0), 0..49);
    assert_eq!(visible_positions(20, 10.0, 0.0, 400.0), 0..20);
    assert_eq!(visible_positions(20, 10.0, 5000.0, 400.0), 20..20);
    assert_eq!(visible_positions(0, 10.0, 0.0, 400.0), 0..0);
    assert_eq!(visible_positions(5, 0.0, 0.0, 400.0), 0..5);
}

#[test]
fn slots_fold_hidden_rows_into_gaps_and_keep_the_input() {
    let placement = create_at(2);
    let slots = prompt_list_slots(10_001, 5_000..5_002, 2, placement);
    assert_eq!(
        slots,
        vec![
            PromptListSlot::Gap(2),
            PromptListSlot::Item(PromptListItem::Prompt { replaces: None }),
            PromptListSlot::Gap(4_997),
            PromptListSlot::Item(PromptListItem::Row(4_999)),
            PromptListSlot::Item(PromptListItem::Row(5_000)),
            PromptListSlot::Gap(4_999),
        ]
    );
    let built = slots
        .iter()
        .filter(|slot| matches!(slot, PromptListSlot::Item(_)))
        .count();
    assert_eq!(built, 3);
}

#[test]
fn slots_cover_every_position_exactly_once() {
    let placement = rename_at(30);
    for visible in [0..10, 25..35, 40..50] {
        let slots = prompt_list_slots(50, visible, 30, placement);
        let covered: usize = slots
            .iter()
            .map(|slot| match slot {
                PromptListSlot::Gap(rows) => *rows,
                PromptListSlot::Item(_) => 1,
            })
            .sum();
        assert_eq!(covered, 50);
        assert!(
            slots.contains(&PromptListSlot::Item(PromptListItem::Prompt {
                replaces: Some(30)
            }))
        );
    }
}

#[test]
fn revealing_a_row_scrolls_as_little_as_possible() {
    assert!((reveal_scroll_top(100.0, 50.0, 5, 10.0) - 50.0).abs() < f32::EPSILON);
    assert!((reveal_scroll_top(100.0, 50.0, 20, 10.0) - 160.0).abs() < f32::EPSILON);
    assert!((reveal_scroll_top(100.0, 50.0, 12, 10.0) - 100.0).abs() < f32::EPSILON);
}
