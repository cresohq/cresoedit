use serde::{Deserialize, Serialize};

use super::ImageSize;

/// Maximum number of shapes in one image edit.
pub const MAX_ANNOTATIONS: usize = 32;

/// A stroke tool available in the annotation interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationShape {
    /// An arrow pointing from the first point to the second.
    #[default]
    Arrow,
    /// A rectangle between opposite corners.
    Rectangle,
    /// A circle inscribed in the drag box.
    Circle,
}

/// A named, opaque stroke color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationColor {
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
    /// Stroke color as red, green and blue bytes.
    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Red => [244, 60, 53],
            Self::Yellow => [255, 215, 54],
            Self::Blue => [59, 130, 246],
            Self::White => [255, 255, 255],
            Self::Black => [0, 0, 0],
        }
    }
}

/// A shape positioned in oriented image pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct Annotation {
    /// Geometry drawn between the two points.
    pub shape: AnnotationShape,
    /// Stroke color.
    pub color: AnnotationColor,
    /// Starting point as x and y.
    pub start: [u32; 2],
    /// Ending point as x and y.
    pub end: [u32; 2],
}

impl Annotation {
    /// Whether the shape has usable dimensions within the image edges.
    pub fn fits(self, size: ImageSize) -> bool {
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

    /// The stroke's successive points in image pixels, shared by preview and export.
    pub fn path(self, width: f64) -> Vec<[f64; 2]> {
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
                // Keep the polygon close to a curve, including when zoomed on large images.
                (0..=128)
                    .map(|step| {
                        let angle = std::f64::consts::TAU * f64::from(step) / 128.0;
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
}

/// Stroke width in source-image pixels.
pub fn annotation_width(size: ImageSize) -> f64 {
    (f64::from(size.width.min(size.height)) * 0.006).clamp(2.0, 24.0)
}
