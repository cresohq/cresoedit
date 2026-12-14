use creso_extensions::editors::PageSize;

use super::super::layout::{CanvasLayout, PAGE_GAP};
use super::plan_tiles;

fn strip() -> CanvasLayout {
    // Ten 1024 × 1024 pages at zoom 0.5 on a 2× display (scale 1): each page is 2 × 2 tiles of
    // 256 screen pixels.
    let pages = vec![
        PageSize {
            width: 1024,
            height: 1024,
        };
        10
    ];
    CanvasLayout::new(&pages, 0.5, (544.0, 400.0))
}

#[test]
fn visible_tiles_come_first_from_the_middle_then_the_screen_ahead() {
    let layout = strip();
    let plan = plan_tiles(&layout, (0.0, 0.0), (544.0, 400.0), 1000, true, 100);
    // The view (0..400) shows rows 0 and 1 of page 0.
    assert_eq!(plan.visible.len(), 4);
    assert!(plan.visible.iter().all(|tile| tile.key.page == 0));
    let first = plan.visible.first().map(|tile| tile.key);
    assert!(
        first.is_some_and(|key| key.row == 0),
        "the middle of the view is on row 0"
    );
    // The screen below (400..800) reaches into page 1.
    let ahead: Vec<u32> = plan.wanted.iter().skip(4).map(|key| key.page).collect();
    assert!(!ahead.is_empty() && ahead.iter().all(|page| *page == 1));
    assert!(plan.wanted.iter().all(|key| plan.tile(*key).is_some()));
}

#[test]
fn the_lookahead_follows_the_scroll_and_the_cache_size() {
    let layout = strip();
    let top_of_page_3 = 3.0f32.mul_add(512.0 + PAGE_GAP, PAGE_GAP);
    let up = plan_tiles(
        &layout,
        (0.0, top_of_page_3),
        (544.0, 400.0),
        1000,
        false,
        100,
    );
    assert!(
        up.wanted
            .iter()
            .skip(up.visible.len())
            .all(|key| key.page == 2)
    );
    let capped = plan_tiles(&layout, (0.0, 0.0), (544.0, 400.0), 1000, true, 5);
    assert_eq!(
        capped.wanted.len(),
        5,
        "the screen ahead only as far as the cache holds"
    );
    let small = plan_tiles(&layout, (0.0, 0.0), (544.0, 400.0), 1000, true, 1);
    assert_eq!(
        small.wanted.len(),
        4,
        "every visible tile, even beyond the cache"
    );
    let hidden = plan_tiles(&layout, (0.0, 0.0), (0.0, 0.0), 1000, true, 100);
    assert!(hidden.visible.is_empty() && hidden.wanted.is_empty());
}
