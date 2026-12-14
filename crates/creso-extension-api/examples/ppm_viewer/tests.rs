use creso_extension_api::editors::{
    CanvasPoint, Input, InputParams, Modifiers, Overlay, PointerAction, Selection, TileParams,
};

use super::{Image, Viewer, parse};

/// A 2 × 2 image: red, green / blue, white.
fn image() -> Image {
    Image {
        width: 2,
        height: 2,
        rgb: vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255],
    }
}

fn tile(scale: f32, x: u32, y: u32, width: u32, height: u32) -> TileParams {
    TileParams {
        page: 0,
        scale,
        x,
        y,
        width,
        height,
        path: String::new(),
    }
}

fn pointer(action: PointerAction, x: f32, y: f32) -> InputParams {
    InputParams {
        input: Input::Pointer {
            action,
            point: CanvasPoint { page: 0, x, y },
            count: 1,
            modifiers: Modifiers::default(),
        },
        selection: Selection::default(),
        visible_rows: 0,
        view_page: None,
        clipboard_path: None,
    }
}

#[test]
fn reads_binary_and_text_files() -> Result<(), String> {
    let mut binary = b"P6\n# a comment\n2 2\n255\n".to_vec();
    binary.extend_from_slice(&image().rgb);
    assert_eq!(parse(&binary)?, image());
    let text = "P3 2 2 15\n15 0 0  0 15 0\n0 0 15  15 15 15 # end\n";
    assert_eq!(parse(text.as_bytes())?, image());
    let mut wide = b"P6 1 1 65535\n".to_vec();
    wide.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0x80, 0]);
    assert_eq!(parse(&wide)?.rgb, vec![255, 0, 127]);
    assert!(parse(b"P5 1 1 255\n\0").is_err());
    assert!(parse(b"P6 2 2 255\n\0\0\0").is_err(), "pixels missing");
    assert!(parse(b"P6 0 2 255\n").is_err());
    Ok(())
}

#[test]
fn tiles_scale_with_nearest_neighbor_sampling() {
    let image = image();
    // At scale 2 the picture is 4 × 4; its top-right 2 × 2 tile is green.
    let pixels = image.tile(&tile(2.0, 2, 0, 2, 2));
    assert_eq!(pixels.len(), 2 * 2 * 4);
    assert!(
        pixels
            .chunks_exact(4)
            .all(|pixel| pixel == [0, 255, 0, 255])
    );
    // At scale 0.5 one pixel shows the image's middle.
    assert_eq!(image.tile(&tile(0.5, 0, 0, 1, 1)), vec![255, 255, 255, 255]);
}

#[test]
fn a_drag_selects_a_rectangle_shown_as_an_overlay() {
    let mut viewer = Viewer {
        path: String::new(),
        image: Image {
            width: 100,
            height: 50,
            rgb: vec![0; 100 * 50 * 3],
        },
        anchor: None,
        selection: None,
    };
    viewer.input(pointer(PointerAction::Down, 10.2, 40.0));
    let drag = viewer.input(pointer(PointerAction::Drag, 30.0, 10.0));
    let overlays = drag
        .canvas
        .and_then(|update| update.overlays)
        .unwrap_or_default();
    assert!(
        matches!(overlays.first(), Some(Overlay::Rect { region, .. })
        if (region.x, region.y, region.width, region.height) == (10.0, 10.0, 20.0, 30.0))
    );
    assert!(drag.status.is_some_and(|status| status.contains("20 × 30")));
    // Outside the image the selection stops at its edge.
    viewer.input(pointer(PointerAction::Up, 500.0, -5.0));
    assert_eq!(viewer.selection, Some([10.0, 0.0, 90.0, 40.0]));
    let copied = viewer.input(InputParams {
        input: Input::Copy,
        ..pointer(PointerAction::Up, 0.0, 0.0)
    });
    assert_eq!(copied.clipboard.as_deref(), Some("10 0 90 40"));
    let cleared = viewer.input(InputParams {
        input: Input::Key {
            key: "escape".into(),
            modifiers: Modifiers::default(),
        },
        ..pointer(PointerAction::Up, 0.0, 0.0)
    });
    assert_eq!(
        cleared.canvas.and_then(|update| update.overlays),
        Some(Vec::new())
    );
    assert!(viewer.layout().validate().is_ok());
}
