use creso_extensions::editors::PageSize;

use super::{
    CanvasLayout, PAGE_GAP, TileKey, fit_page_zoom, fit_width_zoom, next_zoom, scale_milli,
};

const fn page(width: u32, height: u32) -> PageSize {
    PageSize { width, height }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn pages_stack_with_gaps_and_center_in_wide_viewports() {
    let layout = CanvasLayout::new(&[page(1000, 500)], 1.0, (800.0, 600.0));
    let frame = layout.frames().first().copied();
    assert_eq!(frame.map(|f| (f.left, f.top)), Some((PAGE_GAP, PAGE_GAP)));
    assert_eq!(layout.size(), (1032.0, 600.0), "at least the viewport");
    assert_eq!(layout.max_scroll((800.0, 600.0)), (232.0, 0.0));
    let wide = CanvasLayout::new(&[page(1000, 500)], 1.0, (2000.0, 600.0));
    assert_eq!(wide.frames().first().map(|f| f.left), Some(500.0));
    let pages = CanvasLayout::new(&[page(100, 100), page(200, 50)], 2.0, (10.0, 10.0));
    let tops: Vec<f32> = pages.frames().iter().map(|f| f.top).collect();
    assert_eq!(
        tops,
        vec![PAGE_GAP, 3.0f32.mul_add(PAGE_GAP, 200.0) - PAGE_GAP]
    );
    assert_eq!(pages.size(), (432.0, 3.0f32.mul_add(PAGE_GAP, 300.0)));
}

#[test]
fn points_map_to_the_page_under_them_or_the_pressed_page() {
    let layout = CanvasLayout::new(&[page(100, 100), page(100, 100)], 2.0, (0.0, 0.0));
    let first = layout.point_at(PAGE_GAP + 20.0, PAGE_GAP + 40.0, None);
    assert_eq!(first.map(|p| (p.page, p.x, p.y)), Some((0, 10.0, 20.0)));
    // Between the pages: the nearer one.
    let second_top = 2.0f32.mul_add(PAGE_GAP, 200.0);
    let below = layout.point_at(PAGE_GAP, second_top - 2.0, None);
    assert_eq!(below.map(|p| p.page), Some(1));
    let above = layout.point_at(PAGE_GAP, second_top - PAGE_GAP + 2.0, None);
    assert_eq!(above.map(|p| p.page), Some(0));
    // Far below the last page: still the last one.
    assert_eq!(
        layout.point_at(0.0, 10_000.0, None).map(|p| p.page),
        Some(1)
    );
    // A drag that left the pressed page keeps its coordinates.
    let drag = layout.point_at(PAGE_GAP, second_top + 20.0, Some(0));
    assert_eq!(drag.map(|p| (p.page, p.y)), Some((0, 118.0)));
    assert!(layout.point_at(0.0, 0.0, Some(5)).is_none());
    let back = layout.to_content(1, 10.0, 20.0);
    assert_eq!(back, Some((PAGE_GAP + 20.0, second_top + 40.0)));
    assert!(
        CanvasLayout::new(&[], 1.0, (10.0, 10.0))
            .point_at(0.0, 0.0, None)
            .is_none()
    );
}

#[test]
fn tiles_cover_the_area_in_device_pixels() {
    let layout = CanvasLayout::new(&[page(1000, 500)], 1.0, (800.0, 600.0));
    let all = layout.tiles([0.0, 0.0, 2000.0, 2000.0], 1000);
    let keys: Vec<(u32, u32)> = all.iter().map(|t| (t.key.column, t.key.row)).collect();
    assert_eq!(keys, vec![(0, 0), (1, 0)]);
    let last = all.last().copied();
    assert_eq!(last.map(|t| t.pixels), Some([512, 0, 488, 500]));
    assert!(
        last.is_some_and(|t| close(t.content[0], PAGE_GAP + 512.0) && close(t.content[2], 488.0))
    );
    // A Retina display at zoom 1: twice the pixels in the same place.
    let retina = layout.tiles([0.0, 0.0, 2000.0, 2000.0], 2000);
    assert_eq!(retina.len(), 8);
    let tile = retina
        .iter()
        .find(|t| t.key.column == 1 && t.key.row == 1)
        .copied();
    assert_eq!(tile.map(|t| t.pixels), Some([512, 512, 512, 488]));
    assert!(tile.is_some_and(|t| close(t.content[0], PAGE_GAP + 256.0)
        && close(t.content[1], PAGE_GAP + 256.0)
        && close(t.content[3], 244.0)));
    // A tile can be placed from its key alone, also at another zoom.
    for planned in &retina {
        assert_eq!(layout.tile_content(planned.key), Some(planned.content));
    }
    let outside = TileKey {
        page: 0,
        scale_milli: 2000,
        column: 9,
        row: 0,
    };
    assert_eq!(layout.tile_content(outside), None);
    // Only what the area touches.
    let left = layout.tiles([0.0, 0.0, PAGE_GAP + 100.0, 50.0], 1000);
    assert_eq!(
        left.iter().map(|t| t.key.column).collect::<Vec<_>>(),
        vec![0]
    );
    assert!(
        layout
            .tiles([0.0, 0.0, PAGE_GAP - 1.0, 600.0], 1000)
            .is_empty(),
        "the margin"
    );
}

#[test]
fn tiles_skip_pages_outside_the_area() {
    let pages = vec![page(100, 100); 1000];
    let layout = CanvasLayout::new(&pages, 1.0, (200.0, 200.0));
    let top = 500.0f32.mul_add(100.0 + PAGE_GAP, PAGE_GAP);
    let tiles = layout.tiles([0.0, top, 200.0, 50.0], 1000);
    assert_eq!(
        tiles.iter().map(|t| t.key.page).collect::<Vec<_>>(),
        vec![500]
    );
}

#[test]
fn regions_name_the_tiles_they_touch() {
    let layout = CanvasLayout::new(&[page(1000, 1000), page(1000, 1000)], 0.5, (800.0, 600.0));
    let keys = layout.tiles_in_region(1, [600.0, 0.0, 10.0, 10.0], 1000);
    let key = |page, column, row| TileKey {
        page,
        scale_milli: 1000,
        column,
        row,
    };
    // Page pixel 600 is device pixel 600 at scale 1 (zoom 0.5 on a 2× display).
    assert_eq!(keys, vec![key(1, 1, 0)]);
    let empty = layout.tiles_in_region(0, [10.0, 10.0, 0.0, 0.0], 1000);
    assert_eq!(empty, vec![key(0, 0, 0)], "a point still redraws its tile");
    assert_eq!(
        layout.tiles_in_region(7, [0.0, 0.0, 1.0, 1.0], 1000),
        Vec::new()
    );
}

#[test]
fn zoom_steps_fits_and_anchors() {
    assert!(close(next_zoom(1.0, true), 1.25));
    assert!(close(next_zoom(1.0, false), 0.9));
    assert!(close(next_zoom(1.1, true), 1.25));
    assert!(close(next_zoom(16.0, true), 16.0));
    assert!(close(next_zoom(0.05, false), 0.05));
    assert_eq!(scale_milli(1.0, 2.0), 2000);
    assert_eq!(scale_milli(0.333_3, 1.0), 333);
    assert_eq!(scale_milli(f32::NAN, 1.0), 1000);
    let pages = [page(1000, 2000)];
    assert!(close(fit_width_zoom(&pages, 532.0), 0.5));
    assert!(close(fit_page_zoom(&pages, (2032.0, 1032.0)), 0.5));
}
