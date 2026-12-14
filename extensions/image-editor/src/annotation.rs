//! Shapes drawn on an image: arrows, rectangles and circles in a few opaque colors.

use creso_extension_api::editors::Tone;
use serde::{Deserialize, Serialize};

use crate::types::ImageSize;

/// A stroke tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AnnotationShape {
    /// An arrow pointing from the first point to the second.
    #[default]
    Arrow,
    /// A rectangle between opposite corners.
    Rectangle,
    /// A circle inscribed in the drag box.
    Circle,
}

impl AnnotationShape {
    /// Every shape, in toolbar order.
    pub(crate) const ALL: [Self; 3] = [Self::Arrow, Self::Rectangle, Self::Circle];

    /// Toolbar id.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Arrow => "arrow",
            Self::Rectangle => "rectangle",
            Self::Circle => "circle",
        }
    }

    /// Toolbar label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Arrow => "Arrow",
            Self::Rectangle => "Rectangle",
            Self::Circle => "Circle",
        }
    }
}

/// A named, opaque stroke color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AnnotationColor {
    /// Bright red.
    #[default]
    Red,
    /// Yellow.
    Yellow,
    /// Blue.
    Blue,
    /// White.
    White,
    /// Black.
    Black,
}

impl AnnotationColor {
    /// Every color, in the order the color list shows them.
    pub(crate) const ALL: [Self; 5] = [
        Self::Red,
        Self::Yellow,
        Self::Blue,
        Self::White,
        Self::Black,
    ];

    /// Stroke color as red, green and blue bytes.
    pub(crate) const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Red => [244, 60, 53],
            Self::Yellow => [255, 215, 54],
            Self::Blue => [59, 130, 246],
            Self::White => [255, 255, 255],
            Self::Black => [0, 0, 0],
        }
    }

    /// Id in the color list.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Yellow => "yellow",
            Self::Blue => "blue",
            Self::White => "white",
            Self::Black => "black",
        }
    }

    /// Name in the toolbar and the color list.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Yellow => "Yellow",
            Self::Blue => "Blue",
            Self::White => "White",
            Self::Black => "Black",
        }
    }

    /// The color with list id `id`.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|color| color.id() == id)
    }

    /// The theme color closest to it, for the shape that follows the pointer while it is drawn.
    pub(crate) const fn tone(self) -> Tone {
        match self {
            Self::Red => Tone::Danger,
            Self::Yellow => Tone::Warning,
            Self::Blue => Tone::Accent,
            Self::White | Self::Black => Tone::Highlight,
        }
    }
}

/// A shape positioned in image pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct Annotation {
    /// Geometry drawn between the two points.
    pub(crate) shape: AnnotationShape,
    /// Stroke color.
    pub(crate) color: AnnotationColor,
    /// Starting point as x and y.
    pub(crate) start: [u32; 2],
    /// Ending point as x and y.
    pub(crate) end: [u32; 2],
}

impl Annotation {
    /// Whether the shape has usable dimensions within the image edges.
    pub(crate) fn fits(self, size: ImageSize) -> bool {
        let [x, y] = self.start;
        let [end_x, end_y] = self.end;
        x <= size.width
            && end_x <= size.width
            && y <= size.height
            && end_y <= size.height
            && match self.shape {
                AnnotationShape::Arrow => self.start != self.end,
                AnnotationShape::Rectangle | AnnotationShape::Circle => x != end_x && y != end_y,
            }
    }

    /// The stroke's successive points in image pixels, shared by the drawn shape and the shape
    /// that follows the pointer. `steps` is the number of segments of a circle.
    pub(crate) fn path(self, width: f64, steps: u32) -> Vec<[f64; 2]> {
        let [x, y] = self.start.map(f64::from);
        let [end_x, end_y] = self.end.map(f64::from);
        match self.shape {
            AnnotationShape::Rectangle => {
                vec![[x, y], [end_x, y], [end_x, end_y], [x, end_y], [x, y]]
            }
            AnnotationShape::Circle => {
                let radius = (end_x - x).abs().min((end_y - y).abs()) / 2.0;
                let center_x = f64::midpoint(x, end_x);
                let center_y = f64::midpoint(y, end_y);
                let steps = steps.max(8);
                (0..=steps)
                    .map(|step| {
                        let angle = std::f64::consts::TAU * f64::from(step) / f64::from(steps);
                        [
                            radius.mul_add(angle.cos(), center_x),
                            radius.mul_add(angle.sin(), center_y),
                        ]
                    })
                    .collect()
            }
            AnnotationShape::Arrow => {
                let dx = end_x - x;
                let dy = end_y - y;
                let length = dx.hypot(dy);
                if length == 0.0 {
                    return Vec::new();
                }
                let head = (width * 4.0).min(length * 0.45);
                let base_x = (dx / length).mul_add(-head, end_x);
                let base_y = (dy / length).mul_add(-head, end_y);
                let wing_x = -dy / length * head * 0.55;
                let wing_y = dx / length * head * 0.55;
                vec![
                    [x, y],
                    [end_x, end_y],
                    [base_x + wing_x, base_y + wing_y],
                    [end_x, end_y],
                    [base_x - wing_x, base_y - wing_y],
                ]
            }
        }
    }

    /// The box the drawn stroke covers, `[left, top, right, bottom]`, with room for its width.
    pub(crate) fn bounds(self, width: f64) -> [f64; 4] {
        let points = self.path(width, 32);
        let margin = width + 2.0;
        let (mut left, mut top) = (f64::INFINITY, f64::INFINITY);
        let (mut right, mut bottom) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for [x, y] in points {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
        if !left.is_finite() {
            return [0.0; 4];
        }
        [left - margin, top - margin, right + margin, bottom + margin]
    }
}

/// Stroke width in image pixels.
pub(crate) fn annotation_width(size: ImageSize) -> f64 {
    (f64::from(size.width.min(size.height)) * 0.006).clamp(2.0, 24.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: ImageSize = ImageSize {
        width: 100,
        height: 80,
    };

    fn mark(shape: AnnotationShape, start: [u32; 2], end: [u32; 2]) -> Annotation {
        Annotation {
            shape,
            color: AnnotationColor::Red,
            start,
            end,
        }
    }

    #[test]
    fn shapes_need_room_inside_the_image() {
        assert!(mark(AnnotationShape::Arrow, [0, 0], [100, 80]).fits(SIZE));
        assert!(!mark(AnnotationShape::Arrow, [5, 5], [5, 5]).fits(SIZE));
        assert!(!mark(AnnotationShape::Rectangle, [5, 5], [5, 40]).fits(SIZE));
        assert!(!mark(AnnotationShape::Circle, [5, 5], [101, 40]).fits(SIZE));
    }

    #[test]
    fn bounds_cover_the_arrow_head_and_the_stroke() {
        let arrow = mark(AnnotationShape::Arrow, [10, 40], [60, 40]);
        let [left, top, right, bottom] = arrow.bounds(4.0);
        assert!(left < 10.0 && right > 60.0);
        // The head spreads above and below the shaft.
        assert!(top < 40.0 - 4.0 && bottom > 40.0 + 4.0);
        let circle = mark(AnnotationShape::Circle, [10, 10], [30, 50]);
        assert_eq!(circle.path(2.0, 16).len(), 17);
    }

    #[test]
    fn colors_round_trip_through_their_ids() {
        for color in AnnotationColor::ALL {
            assert_eq!(AnnotationColor::from_id(color.id()), Some(color));
        }
        assert_eq!(AnnotationColor::from_id("green"), None);
    }
}
