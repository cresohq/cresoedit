use serde_json::json;

use super::*;

#[test]
fn rotations_serialize_as_degrees_and_turn_both_ways() -> Result<(), serde_json::Error> {
    assert_eq!(serde_json::to_value(PageRotation::Clockwise)?, json!(90));
    assert_eq!(
        serde_json::from_value::<PageRotation>(json!(270))?,
        PageRotation::CounterClockwise
    );
    assert!(serde_json::from_value::<PageRotation>(json!(45)).is_err());
    assert_eq!(
        PageRotation::None.rotate_left(),
        PageRotation::CounterClockwise
    );
    assert_eq!(
        PageRotation::CounterClockwise.rotate_right(),
        PageRotation::None
    );
    assert_eq!(PageRotation::Half.rotate_right().degrees(), 270);
    assert!(PageRotation::Clockwise.swaps_axes() && !PageRotation::Half.swaps_axes());
    let size = PageSize {
        width: 612.0,
        height: 792.0,
    };
    assert_eq!(size.rotated(PageRotation::Clockwise).width, 792.0);
    assert_eq!(size.rotated(PageRotation::Half), size);
    Ok(())
}

#[test]
fn render_limits_cover_sides_and_bytes() {
    assert_eq!(render_buffer_len(10, 20), Some(800));
    assert_eq!(render_buffer_len(0, 20), None);
    assert_eq!(render_buffer_len(MAX_RENDER_SIDE + 1, 1), None);
    assert_eq!(render_buffer_len(4096, 4096), Some(MAX_RENDER_BYTES));
    assert_eq!(render_buffer_len(8192, 8192), None);
    let clip = RenderClip {
        x: 10,
        y: 0,
        width: 90,
        height: 50,
    };
    assert!(clip.fits(100, 50));
    assert!(!clip.fits(99, 50));
    assert!(!RenderClip { width: 0, ..clip }.fits(100, 50));
}

#[test]
fn page_lists_need_unique_pages_in_range() {
    let page = |source| SavePage {
        source,
        rotation: PageRotation::None,
    };
    assert_eq!(validate_page_list(&[page(1), page(0)], 2), Ok(()));
    assert_eq!(validate_page_list(&[], 2), Err(PageListError::Empty));
    assert_eq!(
        validate_page_list(&[page(0), page(0)], 2),
        Err(PageListError::Duplicate(0))
    );
    assert_eq!(
        validate_page_list(&[page(2)], 2),
        Err(PageListError::OutOfRange(2))
    );
}

#[test]
fn search_chunks_must_stay_in_range_and_progress() {
    let hit = |page, start| SearchHit {
        page,
        start,
        len: 2,
    };
    assert!(valid_matches(&[hit(0, 1), hit(1, 0)], Some(2), 0, 2, 5));
    assert!(valid_matches(&[], None, 3, 16, 5));
    assert!(!valid_matches(&[hit(2, 0)], Some(2), 0, 2, 5));
    assert!(!valid_matches(&[hit(1, 0), hit(0, 0)], None, 0, 2, 5));
    assert!(!valid_matches(&[], Some(0), 0, 2, 5));
    assert!(!valid_matches(&[], Some(5), 4, 2, 5));
}

#[test]
fn requests_and_responses_round_trip_with_ids() -> Result<(), serde_json::Error> {
    let render = PagedRequest::Render {
        id: 7,
        page: 2,
        rotation: PageRotation::Half,
        scale: 2.0,
        clip: None,
        output: "/tmp/out".into(),
    };
    assert_eq!(
        serde_json::to_value(&render)?,
        json!({"type": "render", "id": 7, "page": 2, "rotation": 180, "scale": 2.0, "output": "/tmp/out"})
    );
    assert_eq!(render.id(), 7);
    let save = PagedRequest::Save {
        id: 8,
        output: "/tmp/a.pdf".into(),
        pages: vec![SavePage {
            source: 1,
            rotation: PageRotation::Clockwise,
        }],
        markup: vec![Markup::Highlight {
            page: 1,
            quads: vec![[1.0, 2.0, 3.0, 4.0]],
            color: MarkupColor([255, 215, 54]),
        }],
    };
    let value = serde_json::to_value(&save)?;
    assert_eq!(value.pointer("/markup/0/color"), Some(&json!("#FFD736")));
    assert_eq!(serde_json::from_value::<PagedRequest>(value)?, save);
    let text: PagedResponse = serde_json::from_value(json!({
        "type": "text", "id": 3,
        "chars": [{"c": "a", "rect": [0.0, 0.0, 5.0, 9.0]}, {"c": " "}]
    }))?;
    assert_eq!(text.id(), 3);
    let PagedResponse::Text { chars, .. } = text else {
        return Err(serde::de::Error::custom("expected text"));
    };
    assert_eq!(chars.get(1).and_then(|c| c.rect), None);
    assert_eq!(
        serde_json::from_value::<PagedResponse>(json!({"type": "error", "id": 4, "message": "x"}))?
            .id(),
        4
    );
    Ok(())
}

#[test]
fn markup_colors_and_validity() {
    assert_eq!(
        MarkupColor::parse("#00ff7F"),
        Some(MarkupColor([0, 255, 127]))
    );
    assert_eq!(MarkupColor::parse("00ff7f"), None);
    assert_eq!(MarkupColor::parse("#00ff7"), None);
    let highlight = |quads| Markup::Highlight {
        page: 0,
        quads,
        color: MarkupColor([0, 0, 0]),
    };
    assert!(highlight(vec![[0.0, 0.0, 1.0, 1.0]]).is_valid(1));
    assert!(!highlight(vec![[0.0, 0.0, 1.0, 1.0]]).is_valid(0));
    assert!(!highlight(vec![]).is_valid(1));
    assert!(!highlight(vec![[0.0, 0.0, f32::NAN, 1.0]]).is_valid(1));
    assert!(!highlight(vec![[1.0, 0.0, 1.0, 1.0]]).is_valid(1));
}

#[test]
fn formats_come_from_file_names() {
    assert_eq!(
        DocumentFormat::from_path(std::path::Path::new("a/B.PDF")),
        Some(DocumentFormat::Pdf)
    );
    assert_eq!(
        DocumentFormat::from_path(std::path::Path::new("a.txt")),
        None
    );
    assert!(
        PageSize {
            width: 1.0,
            height: 1.0
        }
        .is_valid()
    );
    assert!(
        !PageSize {
            width: 0.0,
            height: 1.0
        }
        .is_valid()
    );
}
