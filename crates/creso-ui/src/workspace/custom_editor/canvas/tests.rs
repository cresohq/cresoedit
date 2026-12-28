use creso_extensions::editors::{PageSize, Region};
use creso_kit::{point, px};

use super::layout::PAGE_GAP;
use super::{CanvasState, Fit};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// One 2000 × 1000 picture in an 800 × 600 view at window position (100, 50).
fn state() -> CanvasState {
    let mut state = CanvasState::new(vec![PageSize {
        width: 2000,
        height: 1000,
    }]);
    state.viewport = [100.0, 50.0, 800.0, 600.0];
    state
}

#[test]
fn page_events_require_opt_in_and_coalesce_to_the_latest_page() {
    let mut state = pages();
    state.scroll_to((0.0, 100.0));
    assert!(!state.take_view_change());
    state.overlay_page = Some(0);
    assert!(!state.take_view_change());
    state.scroll_to((0.0, 1200.0));
    state.scroll_to((0.0, 2300.0));
    assert!(state.take_view_change());
    assert_eq!(state.overlay_page, Some(2));
    assert!(!state.take_view_change());
    state.scroll_to((0.0, 0.0));
    assert!(state.take_view_change());
    assert!(state.grab_thumb((795.0, 5.0)));
    assert!(state.drag_thumb(590.0, 5.0));
    assert!(state.take_view_change());
    assert_eq!(state.overlay_page, Some(9));
    state.overlay_page = None;
    state.scroll_to((0.0, 0.0));
    assert!(!state.take_view_change());
}

#[test]
fn a_single_picture_opens_fitted_but_never_enlarged() {
    let mut state = state();
    assert!(state.refit());
    assert!(close(state.zoom, 2.0f32.mul_add(-PAGE_GAP, 800.0) / 2000.0));
    let mut small = CanvasState::new(vec![PageSize {
        width: 16,
        height: 16,
    }]);
    small.viewport = [0.0, 0.0, 800.0, 600.0];
    small.refit();
    assert!(close(small.zoom, 1.0), "an icon stays at 100 %");
    let mut waiting = CanvasState::new(Vec::new());
    assert!(!waiting.refit(), "no viewport yet");
}

#[test]
fn window_points_map_to_page_coordinates_with_scroll_and_zoom() {
    let mut state = state();
    state.zoom = 2.0;
    state.scroll = (300.0, 200.0);
    // Window (100 + 10, 50 + 20) is content (310, 220).
    let hit = state.point_at(point(px(110.0), px(70.0)));
    let expected = ((310.0 - PAGE_GAP) / 2.0, (220.0 - PAGE_GAP) / 2.0);
    assert!(hit.is_some_and(|p| p.page == 0 && close(p.x, expected.0) && close(p.y, expected.1)));
    // While pressed, points outside the page keep counting from its corner.
    state.pressed = Some(0);
    let outside = state.point_at(point(px(100.0), px(50.0)));
    assert!(outside.is_some_and(|p| p.x > 0.0 && p.y > 0.0));
    state.scroll = (0.0, 0.0);
    let left = state.point_at(point(px(100.0), px(50.0)));
    assert!(left.is_some_and(|p| p.x < 0.0 && p.y < 0.0));
}

#[test]
fn zoom_keeps_the_anchor_and_scrolling_stays_inside() {
    let mut state = state();
    state.zoom = 1.0;
    state.fit = Some(Fit::Initial);
    assert!(state.scroll_to((500.0, 100.0)));
    assert!(state.ahead_down);
    let before = state.point_at(point(px(300.0), px(250.0)));
    assert!(state.zoom_to(2.0, Some((200.0, 200.0))));
    assert_eq!(state.fit, None, "a manual zoom ends fitting");
    let after = state.point_at(point(px(300.0), px(250.0)));
    assert!(
        before
            .zip(after)
            .is_some_and(|(a, b)| close(a.x, b.x) && close(a.y, b.y))
    );
    assert!(state.scroll_to((-50.0, -50.0)));
    assert_eq!(state.scroll, (0.0, 0.0));
    assert!(!state.ahead_down, "scrolled up");
    assert!(!state.scroll_to((0.0, 0.0)));
    state.scroll_to((1e9, 1e9));
    let (max_x, max_y) = state.layout().max_scroll(state.viewport_size());
    assert_eq!(state.scroll, (max_x, max_y));
    assert!(!state.zoom_to(2.0, None), "same zoom");
}

#[test]
fn fit_modes_follow_the_viewport() {
    let mut state = state();
    assert!(state.set_fit(Fit::Page));
    assert!(close(state.zoom, 2.0f32.mul_add(-PAGE_GAP, 800.0) / 2000.0));
    state.set_fit(Fit::Width);
    state.viewport[2] = 1632.0;
    assert!(state.refit());
    assert!(close(state.zoom, 0.8));
    assert_ne!(state.scale_milli(), 1000);
}

/// Ten 500 × 1000 pages at 100 % in an 800 × 600 view.
fn pages() -> CanvasState {
    let page = PageSize {
        width: 500,
        height: 1000,
    };
    let mut state = CanvasState::new(vec![page; 10]);
    state.viewport = [0.0, 0.0, 800.0, 600.0];
    state.zoom = 1.0;
    state.fit = None;
    state
}

#[test]
fn the_view_page_is_the_page_in_the_middle() {
    let mut state = pages();
    assert_eq!(state.view_page(), Some(0));
    let third = state.layout().to_content(3, 0.0, 500.0);
    let (_, y) = third.unwrap_or_default();
    state.scroll_to((0.0, y - 300.0));
    assert_eq!(state.view_page(), Some(3));
}

#[test]
fn reveal_scrolls_only_when_the_region_is_hidden() {
    let mut state = pages();
    let visible = Region {
        page: 0,
        x: 10.0,
        y: 10.0,
        width: 50.0,
        height: 20.0,
    };
    assert!(!state.reveal(visible), "already in view");
    let hit = Region { page: 4, ..visible };
    assert!(state.reveal(hit));
    let top = state
        .layout()
        .to_content(4, 10.0, 10.0)
        .unwrap_or_default()
        .1;
    assert!(close(state.scroll.1, top - 16.0));
    assert_eq!(state.scroll.0, 0.0, "the hit was already visible across");
    assert!(
        !state.reveal(Region {
            page: 99,
            ..visible
        }),
        "no such page"
    );
}

#[test]
fn scrolling_keys_move_the_view_and_others_pass() {
    let mut state = pages();
    assert_eq!(state.scroll_for_key("pagedown", false), Some((0.0, 540.0)));
    assert_eq!(state.scroll_for_key("down", false), Some((0.0, 40.0)));
    let end = state.layout().max_scroll(state.viewport_size()).1;
    assert_eq!(state.scroll_for_key("down", true), Some((0.0, end)));
    assert_eq!(state.scroll_for_key("end", false), Some((0.0, end)));
    state.scroll_to((0.0, 500.0));
    assert_eq!(state.scroll_for_key("home", false), Some((0.0, 0.0)));
    assert_eq!(state.scroll_for_key("a", false), None);
    assert_eq!(state.scroll_for_key("pagedown", true), None);
}

#[test]
fn deleting_the_last_page_at_the_bottom_keeps_a_page_in_view() {
    let page = PageSize {
        width: 612,
        height: 792,
    };
    let mut state = CanvasState::new(vec![page; 2]);
    state.viewport = [0.0, 0.0, 800.0, 600.0];
    state.fit = None;
    let bottom = state.layout().max_scroll(state.viewport_size()).1;
    state.scroll_to((0.0, bottom));
    assert!(state.scroll.1 > 0.0);
    let _ = state.replace_pages(vec![page]);
    let max = state.layout().max_scroll(state.viewport_size()).1;
    assert!(state.scroll.1 <= max, "the scroll stays inside the content");
    assert_eq!(state.view_page(), Some(0), "the remaining page is in view");
    state.fit = Some(Fit::Width);
    let _ = state.replace_pages(vec![
        PageSize {
            width: 792,
            height: 612,
        };
        1
    ]);
    assert!(close(
        state.zoom,
        super::layout::fit_width_zoom(&state.pages, 800.0)
    ));
}
