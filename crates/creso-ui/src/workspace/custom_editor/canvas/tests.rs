use creso_extensions::editors::PageSize;
use gpui_kit::{point, px};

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
