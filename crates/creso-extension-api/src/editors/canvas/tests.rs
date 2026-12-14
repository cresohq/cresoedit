use serde_json::json;

use super::super::{Effect, Input, Layout, Modifiers, Tone};
use super::{
    Canvas, CanvasPoint, CanvasUpdate, MAX_OVERLAYS, MAX_PAGES, MAX_REDRAW, MAX_SIDE, Overlay,
    PageSize, PointerAction, Region, Surface, Tile, TileFormat,
};

fn rect(x: f32) -> Overlay {
    Overlay::Rect {
        region: Region {
            page: 0,
            x,
            y: 1.0,
            width: 2.0,
            height: 3.0,
        },
        tone: Tone::Accent,
        filled: false,
    }
}

#[test]
fn canvases_have_a_size_or_pages() {
    assert_eq!(Canvas::single(10, 20).validate(), Ok(()));
    assert_eq!(
        Canvas::single(10, 20).page_sizes(),
        vec![PageSize {
            width: 10,
            height: 20
        }]
    );
    assert!(Canvas::single(0, 20).validate().is_err());
    assert!(Canvas::single(MAX_SIDE + 1, 20).validate().is_err());
    let page = PageSize {
        width: 5,
        height: 6,
    };
    let paged = Canvas {
        pages: vec![page; 3],
        ..Canvas::default()
    };
    assert_eq!(paged.validate(), Ok(()));
    assert_eq!(paged.page_sizes().len(), 3);
    let both = Canvas { width: 5, ..paged };
    assert!(both.validate().is_err());
    let too_many = Canvas {
        pages: vec![page; MAX_PAGES + 1],
        ..Canvas::default()
    };
    assert!(too_many.validate().is_err());
    let empty_page = Canvas {
        pages: vec![PageSize::default()],
        ..Canvas::default()
    };
    assert!(empty_page.validate().is_err());
}

#[test]
fn canvas_layouts_need_no_columns() {
    let layout = Layout {
        canvas: Some(Canvas::single(100, 50)),
        ..Layout::default()
    };
    assert_eq!(layout.validate(), Ok(()));
    let bad = Layout {
        canvas: Some(Canvas::single(0, 50)),
        ..Layout::default()
    };
    assert!(bad.validate().is_err());
    let parsed: Layout =
        serde_json::from_value(json!({"canvas": {"width": 4, "height": 3}})).unwrap_or_default();
    assert_eq!(parsed.canvas, Some(Canvas::single(4, 3)));
    assert_eq!(parsed.validate(), Ok(()));
    assert!(
        Layout::default().validate().is_err(),
        "a grid needs columns"
    );
}

#[test]
fn updates_keep_their_limits() {
    let mut update = CanvasUpdate {
        redraw: vec![Region::default(); MAX_REDRAW],
        overlays: Some(vec![rect(0.0); MAX_OVERLAYS]),
        reveal: Some(Region::default()),
        ..CanvasUpdate::default()
    };
    assert_eq!(update.validate(), Ok(()));
    update.redraw.push(Region::default());
    assert!(update.validate().is_err());
    update.redraw.clear();
    update.overlays = Some(vec![rect(f32::INFINITY)]);
    assert!(update.validate().is_err());
    update.overlays = Some(vec![rect(1e30)]);
    assert!(update.validate().is_err(), "far outside every page");
    update.overlays = Some(vec![Overlay::Label {
        page: 0,
        x: 0.0,
        y: 0.0,
        text: "two\nlines".into(),
        tone: Tone::Muted,
    }]);
    assert!(update.validate().is_err());
    update.overlays = Some(vec![rect(0.0); MAX_OVERLAYS + 1]);
    assert!(update.validate().is_err());
    let negative = CanvasUpdate {
        redraw: vec![Region {
            width: -1.0,
            ..Region::default()
        }],
        overlays: None,
        reveal: None,
        ..CanvasUpdate::default()
    };
    assert!(negative.validate().is_err());
    let far = CanvasUpdate {
        reveal: Some(Region {
            y: f32::NAN,
            ..Region::default()
        }),
        ..CanvasUpdate::default()
    };
    assert!(far.validate().is_err(), "reveal regions are checked too");
}

#[test]
fn wire_format() -> Result<(), serde_json::Error> {
    let surface: Surface = serde_json::from_value(json!("canvas"))?;
    assert_eq!(surface, Surface::Canvas);
    let tile: Tile = serde_json::from_value(json!({"format": "rgba"}))?;
    assert_eq!(tile.format, TileFormat::Rgba);
    let overlay: Overlay = serde_json::from_value(json!({
        "shape": "rect", "page": 1, "x": 1, "y": 2, "width": 3, "height": 4, "tone": "accent"
    }))?;
    assert!(matches!(overlay, Overlay::Rect { region, filled: false, .. } if region.page == 1));
    let line: Overlay = serde_json::from_value(
        json!({"shape": "line", "from": [0, 0], "to": [1.5, 2], "tone": "danger"}),
    )?;
    assert!(matches!(line, Overlay::Line { page: 0, .. }));
    let input = Input::Pointer {
        action: PointerAction::Drag,
        point: CanvasPoint {
            page: 2,
            x: 1.5,
            y: -3.0,
        },
        count: 0,
        modifiers: Modifiers::default(),
    };
    let value = serde_json::to_value(&input)?;
    assert_eq!(value.get("type"), Some(&json!("pointer")));
    assert_eq!(value.get("action"), Some(&json!("drag")));
    assert_eq!(serde_json::from_value::<Input>(value)?, input);
    let effect: Effect = serde_json::from_value(json!({
        "canvas": {"redraw": [{"x": 0, "y": 0, "width": 8, "height": 8}], "overlays": []}
    }))?;
    let update = effect.canvas.unwrap_or_default();
    assert!(!update.view_events);
    assert!(serde_json::to_value(&update)?.get("view_events").is_none());
    let opted_in: CanvasUpdate =
        serde_json::from_value(json!({"overlays": [], "view_events": true}))?;
    assert!(opted_in.view_events);
    assert_eq!(update.redraw.len(), 1);
    assert_eq!(update.overlays, Some(Vec::new()));
    Ok(())
}
