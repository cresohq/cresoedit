use creso_core::PaneId;
use creso_extensions::image_api::{
    Annotation, AnnotationColor, AnnotationShape, ImageMode, ImageSelection, ImageSize,
    MAX_ANNOTATIONS,
};

use super::EditPreview;

pub(super) enum EditCanvas {
    Crop(Crop),
    Annotate(Annotations),
    Resize,
}

impl EditCanvas {
    pub(super) fn new(mode: ImageMode, size: ImageSize) -> Self {
        match mode {
            ImageMode::Selection => Self::Crop(Crop {
                selection: ImageSelection {
                    x: 0,
                    y: 0,
                    width: size.width,
                    height: size.height,
                },
                drag: None,
            }),
            ImageMode::Annotate => Self::Annotate(Annotations::default()),
            ImageMode::Resize => Self::Resize,
        }
    }
}

pub(super) struct Crop {
    selection: ImageSelection,
    drag: Option<(PaneId, CropDrag)>,
}

#[derive(Clone, Copy)]
enum Side {
    Near,
    Far,
}

#[derive(Clone, Copy)]
struct CropDrag {
    x: Option<Side>,
    y: Option<Side>,
    initial: ImageSelection,
    start: [f64; 2],
}

impl CropDrag {
    fn begin(
        rect: ImageSelection,
        size: ImageSize,
        start: [f64; 2],
        tolerance: [f64; 2],
    ) -> Option<Self> {
        let [x, y] = to_pixels(start, size);
        let [tx, ty] = to_pixels(tolerance, size);
        let left = f64::from(rect.x);
        let right = f64::from(rect.x + rect.width);
        let top = f64::from(rect.y);
        let bottom = f64::from(rect.y + rect.height);
        if !(left - tx..=right + tx).contains(&x) || !(top - ty..=bottom + ty).contains(&y) {
            return None;
        }
        let x = nearest_side(x, left, right, tx);
        let y = nearest_side(y, top, bottom, ty);
        (x.is_some() || y.is_some()).then_some(Self {
            x,
            y,
            initial: rect,
            start,
        })
    }

    fn update(self, end: [f64; 2], size: ImageSize) -> ImageSelection {
        let [start_x, start_y] = self.start;
        let [end_x, end_y] = end;
        let [dx, dy] = to_pixels([end_x - start_x, end_y - start_y], size);
        let (x, right) = adjust_edges(self.initial.x, self.initial.width, self.x, dx, size.width);
        let (y, bottom) =
            adjust_edges(self.initial.y, self.initial.height, self.y, dy, size.height);
        ImageSelection {
            x,
            y,
            width: right - x,
            height: bottom - y,
        }
    }
}

fn nearest_side(value: f64, near: f64, far: f64, tolerance: f64) -> Option<Side> {
    let a = (value - near).abs();
    let b = (value - far).abs();
    if a.min(b) > tolerance {
        None
    } else if a <= b {
        Some(Side::Near)
    } else {
        Some(Side::Far)
    }
}

fn adjust_edges(near: u32, length: u32, side: Option<Side>, delta: f64, limit: u32) -> (u32, u32) {
    let far = near + length;
    let shifted = |value, min, max| {
        num_traits::cast(
            (f64::from(value) + delta)
                .round()
                .clamp(f64::from(min), f64::from(max)),
        )
        .unwrap_or(value)
    };
    match side {
        Some(Side::Near) => (shifted(near, 0, far - 1), far),
        Some(Side::Far) => (near, shifted(far, near + 1, limit)),
        None => (near, far),
    }
}

fn to_pixels([x, y]: [f64; 2], size: ImageSize) -> [f64; 2] {
    [x * f64::from(size.width), y * f64::from(size.height)]
}

fn annotation_point(point: [f64; 2], size: ImageSize) -> Option<[u32; 2]> {
    let [x, y] = to_pixels(point.map(|axis| axis.clamp(0.0, 1.0)), size);
    Some([num_traits::cast(x.round())?, num_traits::cast(y.round())?])
}

#[derive(Default)]
pub(crate) struct Annotations {
    pub(crate) shape: AnnotationShape,
    pub(crate) color: AnnotationColor,
    pub(crate) marks: Vec<Annotation>,
    draft: Option<(PaneId, Annotation)>,
}

impl EditPreview {
    pub(crate) const fn crop_selection(&self) -> Option<ImageSelection> {
        match &self.canvas {
            EditCanvas::Crop(crop) => Some(crop.selection),
            _ => None,
        }
    }

    pub(crate) const fn annotations(&self) -> Option<&Annotations> {
        match &self.canvas {
            EditCanvas::Annotate(marks) => Some(marks),
            _ => None,
        }
    }

    pub(crate) const fn annotations_mut(&mut self) -> Option<&mut Annotations> {
        match &mut self.canvas {
            EditCanvas::Annotate(marks) => Some(marks),
            _ => None,
        }
    }

    pub(crate) fn visible_annotations(&self) -> Vec<Annotation> {
        let Some(marks) = self.annotations() else {
            return Vec::new();
        };
        marks
            .marks
            .iter()
            .copied()
            .chain(
                marks
                    .draft
                    .map(|(_, mark)| mark)
                    .filter(|mark| mark.fits(self.image.size())),
            )
            .collect()
    }

    pub(crate) fn begin_canvas_drag(&mut self, pane: PaneId, point: [f64; 2], tolerance: [f64; 2]) {
        let size = self.image.size();
        match &mut self.canvas {
            EditCanvas::Crop(crop) => {
                crop.drag = CropDrag::begin(crop.selection, size, point, tolerance)
                    .map(|drag| (pane, drag));
            }
            EditCanvas::Annotate(marks) => {
                if marks.marks.len() < MAX_ANNOTATIONS
                    && point.iter().all(|axis| (0.0..=1.0).contains(axis))
                    && let Some(start) = annotation_point(point, size)
                {
                    marks.draft = Some((
                        pane,
                        Annotation {
                            shape: marks.shape,
                            color: marks.color,
                            start,
                            end: start,
                        },
                    ));
                }
            }
            EditCanvas::Resize => {}
        }
    }

    pub(crate) fn update_canvas_drag(
        &mut self,
        pane: PaneId,
        point: [f64; 2],
        finished: bool,
    ) -> bool {
        let size = self.image.size();
        match &mut self.canvas {
            EditCanvas::Crop(crop) => {
                let Some((_, drag)) = crop.drag.filter(|(origin, _)| *origin == pane) else {
                    return false;
                };
                let selection = drag.update(point, size);
                let changed = selection != crop.selection;
                crop.selection = selection;
                if finished {
                    crop.drag = None;
                }
                changed
            }
            EditCanvas::Annotate(marks) => {
                let Some((_, mark)) = marks.draft.as_mut().filter(|(origin, _)| *origin == pane)
                else {
                    return false;
                };
                if let Some(end) = annotation_point(point, size) {
                    mark.end = end;
                }
                if finished
                    && let Some((_, mark)) = marks.draft.take()
                    && mark.fits(size)
                {
                    marks.marks.push(mark);
                }
                true
            }
            EditCanvas::Resize => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: ImageSize = ImageSize {
        width: 200,
        height: 100,
    };
    const FULL: ImageSelection = ImageSelection {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    };

    #[test]
    fn edges_move_independently_and_cannot_cross() -> Result<(), &'static str> {
        let left = CropDrag::begin(FULL, SIZE, [0.01, 0.5], [0.03; 2]).ok_or("left edge")?;
        assert_eq!(
            left.update([0.26, 0.24], SIZE),
            ImageSelection {
                x: 50,
                width: 150,
                ..FULL
            }
        );
        assert_eq!(left.update([1.5, 0.5], SIZE).width, 1);
        assert!(CropDrag::begin(FULL, SIZE, [0.5; 2], [0.03; 2]).is_none());
        Ok(())
    }

    #[test]
    fn corners_move_two_sides_and_can_expand_back_to_full_size() -> Result<(), &'static str> {
        let corner = CropDrag::begin(FULL, SIZE, [1.0; 2], [0.03; 2]).ok_or("corner")?;
        assert_eq!(
            corner.update([0.75, 0.6], SIZE),
            ImageSelection {
                width: 150,
                height: 60,
                ..FULL
            }
        );
        assert_eq!(corner.update([1.1; 2], SIZE), FULL);
        Ok(())
    }
}
