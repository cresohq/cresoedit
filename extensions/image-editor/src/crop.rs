//! Dragging the edges and corners of the crop rectangle, in image pixels.

use crate::types::{ImageSize, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Near,
    Far,
}

/// A drag that started on an edge or corner of the crop rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CropDrag {
    x: Option<Side>,
    y: Option<Side>,
    initial: Rect,
    start: [f64; 2],
}

impl CropDrag {
    /// A drag from `start` when it is within `tolerance` pixels of an edge of `rect`.
    pub(crate) fn begin(rect: Rect, start: [f64; 2], tolerance: f64) -> Option<Self> {
        let [x, y] = start;
        let left = f64::from(rect.x);
        let right = f64::from(rect.x + rect.width);
        let top = f64::from(rect.y);
        let bottom = f64::from(rect.y + rect.height);
        if !(left - tolerance..=right + tolerance).contains(&x)
            || !(top - tolerance..=bottom + tolerance).contains(&y)
        {
            return None;
        }
        let x = nearest_side(x, left, right, tolerance);
        let y = nearest_side(y, top, bottom, tolerance);
        (x.is_some() || y.is_some()).then_some(Self {
            x,
            y,
            initial: rect,
            start,
        })
    }

    /// The rectangle with the dragged edges moved to follow `end`, inside `size`, at least one
    /// pixel wide and high.
    pub(crate) fn update(self, end: [f64; 2], size: ImageSize) -> Rect {
        let [start_x, start_y] = self.start;
        let [end_x, end_y] = end;
        let (x, right) = adjust_edges(
            self.initial.x,
            self.initial.width,
            self.x,
            end_x - start_x,
            size.width,
        );
        let (y, bottom) = adjust_edges(
            self.initial.y,
            self.initial.height,
            self.y,
            end_y - start_y,
            size.height,
        );
        Rect {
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

/// How close to an edge a press must be to grab it: 3 % of the shorter side, at least 6 pixels.
pub(crate) fn tolerance(size: ImageSize) -> f64 {
    (f64::from(size.width.min(size.height)) * 0.03).max(6.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: ImageSize = ImageSize {
        width: 200,
        height: 100,
    };
    const FULL: Rect = Rect {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    };

    #[test]
    fn edges_move_independently_and_cannot_cross() -> Result<(), &'static str> {
        let left = CropDrag::begin(FULL, [2.0, 50.0], 6.0).ok_or("left edge")?;
        assert_eq!(
            left.update([52.0, 24.0], SIZE),
            Rect {
                x: 50,
                width: 150,
                ..FULL
            }
        );
        assert_eq!(left.update([300.0, 50.0], SIZE).width, 1);
        assert!(CropDrag::begin(FULL, [100.0, 50.0], 6.0).is_none());
        assert!(CropDrag::begin(FULL, [100.0, 150.0], 6.0).is_none());
        Ok(())
    }

    #[test]
    fn corners_move_two_sides_and_can_expand_back_to_full_size() -> Result<(), &'static str> {
        let corner = CropDrag::begin(FULL, [200.0, 100.0], 6.0).ok_or("corner")?;
        assert_eq!(
            corner.update([150.0, 60.0], SIZE),
            Rect {
                width: 150,
                height: 60,
                ..FULL
            }
        );
        assert_eq!(corner.update([220.0, 110.0], SIZE), FULL);
        assert!((tolerance(SIZE) - 6.0).abs() < f64::EPSILON);
        Ok(())
    }
}
