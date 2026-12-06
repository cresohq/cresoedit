use super::*;

const LETTER: PageSize = PageSize {
    width: 612.0,
    height: 792.0,
};

#[test]
fn strip_places_pages_with_gaps() {
    let layout = StripLayout::new(&[LETTER, LETTER.rotated(PageRotation::Clockwise)], 0.5);
    let frames = layout.frames();
    assert_eq!(frames.len(), 2);
    assert_eq!(
        frames.first().map(|f| (f.top, f.width, f.height)),
        Some((12.0, 306.0, 396.0))
    );
    assert_eq!(
        frames.get(1).map(|f| (f.top, f.width)),
        Some((420.0, 396.0))
    );
    assert_eq!(layout.height(), 420.0 + 306.0 + 12.0);
    assert_eq!(layout.width(), 396.0 + 24.0);
}

#[test]
fn visible_range_current_page_and_scroll_targets() {
    let layout = StripLayout::new(&[LETTER; 10], 1.0);
    // Each page takes 792 + 12 points.
    assert_eq!(layout.visible_range(0.0, 500.0), 0..1);
    assert_eq!(layout.visible_range(800.0, 900.0), 0..3);
    assert_eq!(layout.visible_range(100_000.0, 500.0), 10..10);
    assert_eq!(layout.with_margin(&(3..5), 1), 2..6);
    assert_eq!(layout.with_margin(&(0..1), 1), 0..2);
    assert_eq!(layout.current_page(0.0, 600.0), 0);
    assert_eq!(layout.current_page(layout.scroll_to_page(4), 600.0), 4);
    assert_eq!(layout.scroll_to_page(0), 0.0);
    assert_eq!(layout.clamp_scroll(-5.0, 600.0), 0.0);
    assert_eq!(layout.clamp_scroll(1e9, 600.0), layout.height() - 600.0);
    assert_eq!(layout.page_left(0, 1000.0), (1000.0 - 612.0) / 2.0);
}

#[test]
fn fit_width_and_zoom_limits() {
    assert!((fit_width_zoom(&[LETTER], 636.0) - 1.0).abs() < 1e-6);
    assert_eq!(fit_width_zoom(&[], 500.0), 1.0);
    assert_eq!(clamp_zoom(100.0), MAX_ZOOM);
    assert_eq!(clamp_zoom(f32::NAN), 1.0);
}

#[test]
fn tiles_cover_large_pages_without_overlap() {
    assert_eq!(
        plan_tiles(800, 600),
        vec![RenderClip {
            x: 0,
            y: 0,
            width: 800,
            height: 600
        }]
    );
    let tiles = plan_tiles(5000, 3000);
    assert_eq!(tiles.len(), 6);
    let area: u64 = tiles
        .iter()
        .map(|tile| u64::from(tile.width) * u64::from(tile.height))
        .sum();
    assert_eq!(area, 5000 * 3000);
    assert!(tiles.iter().all(|tile| tile.fits(5000, 3000)));
}

#[test]
fn page_and_frame_points_round_trip_for_every_rotation() {
    for rotation in [
        PageRotation::None,
        PageRotation::Clockwise,
        PageRotation::Half,
        PageRotation::CounterClockwise,
    ] {
        let frame = page_to_frame(LETTER, rotation, 2.0, (100.0, 50.0));
        let back = frame_to_page(LETTER, rotation, 2.0, frame);
        assert!((back.0 - 100.0).abs() < 1e-3 && (back.1 - 50.0).abs() < 1e-3);
    }
    // The page's top-left corner goes to the frame's top-right after a clockwise turn.
    assert_eq!(
        page_to_frame(LETTER, PageRotation::Clockwise, 1.0, (0.0, 0.0)),
        (792.0, 0.0)
    );
    let rect = page_rect_to_frame(LETTER, PageRotation::Half, 1.0, [0.0, 0.0, 10.0, 20.0]);
    assert_eq!(rect, [602.0, 772.0, 612.0, 792.0]);
}
