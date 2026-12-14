//! The shapes CresoEdit draws above the tiles: the crop rectangle with its handles, and the
//! annotation that follows the pointer. Dragging changes only these, never a tile.

use creso_extension_api::editors::{CanvasUpdate, Overlay, Region, Tone};

use crate::annotation::{Annotation, annotation_width};
use crate::doc::{ImageDoc, Mode};
use crate::types::{ImageSize, Rect};

/// Segments of a circle that follows the pointer.
const DRAFT_CIRCLE_STEPS: u32 = 48;

/// An update that replaces the overlays with the ones the mode shows.
pub(crate) fn update(doc: &ImageDoc) -> CanvasUpdate {
    CanvasUpdate {
        redraw: Vec::new(),
        overlays: Some(shapes(doc)),
        reveal: None,
        ..CanvasUpdate::default()
    }
}

fn shapes(doc: &ImageDoc) -> Vec<Overlay> {
    match &doc.mode {
        Mode::View | Mode::Annotate { draft: None } => Vec::new(),
        Mode::Crop { rect, .. } => crop(*rect, doc.size()),
        Mode::Annotate { draft: Some(mark) } => draft(*mark, doc.size()),
    }
}

fn to_f32(value: f64) -> f32 {
    num_traits::cast(value).unwrap_or_default()
}

fn pixels(value: u32) -> f32 {
    to_f32(f64::from(value))
}

/// The crop rectangle, a handle on each corner and edge, and its size below it.
fn crop(rect: Rect, size: ImageSize) -> Vec<Overlay> {
    let (x, y) = (pixels(rect.x), pixels(rect.y));
    let (width, height) = (pixels(rect.width), pixels(rect.height));
    let handle = to_f32((f64::from(size.width.min(size.height)) * 0.012).max(4.0));
    let mut shapes = vec![Overlay::Rect {
        region: Region {
            page: 0,
            x,
            y,
            width,
            height,
        },
        tone: Tone::Accent,
        filled: false,
    }];
    for (hx, hy) in [
        (x, y),
        (x + width / 2.0, y),
        (x + width, y),
        (x, y + height / 2.0),
        (x + width, y + height / 2.0),
        (x, y + height),
        (x + width / 2.0, y + height),
        (x + width, y + height),
    ] {
        shapes.push(Overlay::Rect {
            region: Region {
                page: 0,
                x: hx - handle / 2.0,
                y: hy - handle / 2.0,
                width: handle,
                height: handle,
            },
            tone: Tone::Accent,
            filled: true,
        });
    }
    shapes.push(Overlay::Label {
        page: 0,
        x,
        y: y + height + handle,
        text: format!("{} × {}", rect.width, rect.height),
        tone: Tone::Accent,
    });
    shapes
}

/// The annotation being drawn, as line segments in the theme color closest to its color.
fn draft(mark: Annotation, size: ImageSize) -> Vec<Overlay> {
    if !mark.fits(size) {
        return Vec::new();
    }
    let points = mark.path(annotation_width(size), DRAFT_CIRCLE_STEPS);
    points
        .windows(2)
        .filter_map(|pair| match pair {
            [[x0, y0], [x1, y1]] => Some(Overlay::Line {
                page: 0,
                from: [to_f32(*x0), to_f32(*y0)],
                to: [to_f32(*x1), to_f32(*y1)],
                tone: mark.color.tone(),
            }),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use creso_extension_api::editors::MAX_OVERLAYS;

    use super::*;
    use crate::annotation::{AnnotationColor, AnnotationShape};

    const SIZE: ImageSize = ImageSize {
        width: 400,
        height: 300,
    };

    #[test]
    fn crop_shows_a_frame_eight_handles_and_its_size() {
        let shapes = crop(Rect::full(SIZE), SIZE);
        assert_eq!(shapes.len(), 10);
        assert!(matches!(
            shapes.last(),
            Some(Overlay::Label { text, .. }) if text == "400 × 300"
        ));
        let update = CanvasUpdate {
            redraw: Vec::new(),
            overlays: Some(shapes),
            reveal: None,
            ..CanvasUpdate::default()
        };
        assert_eq!(update.validate(), Ok(()));
    }

    #[test]
    fn drafts_are_lines_within_the_overlay_limit() {
        let circle = Annotation {
            shape: AnnotationShape::Circle,
            color: AnnotationColor::Blue,
            start: [10, 10],
            end: [200, 200],
        };
        let lines = draft(circle, SIZE);
        assert_eq!(lines.len(), DRAFT_CIRCLE_STEPS as usize);
        assert!(lines.len() <= MAX_OVERLAYS);
        assert!(lines.iter().all(|line| matches!(
            line,
            Overlay::Line {
                tone: Tone::Accent,
                ..
            }
        )));
        // A shape without size shows nothing yet.
        let dot = Annotation {
            end: circle.start,
            ..circle
        };
        assert_eq!(draft(dot, SIZE), []);
    }
}
