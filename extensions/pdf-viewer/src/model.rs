//! Shared types: page sizes and rotations in PDF points, the text layer, and search hits.
//!
//! Page sizes and text boxes use points of the page's `CropBox` in its displayed orientation
//! (after the page's own `/Rotate`), origin at the displayed top-left corner, y pointing down.
//! A rotation the user adds on top turns that space clockwise.

use serde::{Deserialize, Serialize};

/// Rotation the user adds to a page, clockwise in steps of 90°.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    /// Upright.
    #[default]
    None,
    /// 90° clockwise.
    Clockwise,
    /// 180°.
    Half,
    /// 270° clockwise (90° counterclockwise).
    CounterClockwise,
}

impl Rotation {
    const fn quarter_turns(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Clockwise => 1,
            Self::Half => 2,
            Self::CounterClockwise => 3,
        }
    }

    /// The rotation after `turns` quarter turns clockwise.
    pub const fn from_quarter_turns(turns: u8) -> Self {
        match turns % 4 {
            0 => Self::None,
            1 => Self::Clockwise,
            2 => Self::Half,
            _ => Self::CounterClockwise,
        }
    }

    /// This rotation turned 90° further clockwise.
    #[must_use]
    pub const fn rotate_right(self) -> Self {
        Self::from_quarter_turns(self.quarter_turns() + 1)
    }

    /// This rotation turned 90° counterclockwise.
    #[must_use]
    pub const fn rotate_left(self) -> Self {
        Self::from_quarter_turns(self.quarter_turns() + 3)
    }

    /// Both rotations applied one after the other.
    #[must_use]
    pub const fn then(self, other: Self) -> Self {
        Self::from_quarter_turns(self.quarter_turns() + other.quarter_turns())
    }

    /// Whether width and height swap.
    pub const fn swaps_axes(self) -> bool {
        matches!(self, Self::Clockwise | Self::CounterClockwise)
    }
}

/// Size of a page in points, in its displayed orientation.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct PageSize {
    /// Width in points.
    pub width: f32,
    /// Height in points.
    pub height: f32,
}

impl PageSize {
    /// The size after an added rotation.
    #[must_use]
    pub const fn rotated(self, rotation: Rotation) -> Self {
        if rotation.swaps_axes() {
            Self {
                width: self.height,
                height: self.width,
            }
        } else {
            self
        }
    }

    /// A point of the unrotated page in the page turned by `rotation`.
    pub fn rotate_point(self, rotation: Rotation, (x, y): (f32, f32)) -> (f32, f32) {
        let Self { width, height } = self;
        match rotation {
            Rotation::None => (x, y),
            Rotation::Clockwise => (height - y, x),
            Rotation::Half => (width - x, height - y),
            Rotation::CounterClockwise => (y, width - x),
        }
    }

    /// A point of the page turned by `rotation` back on the unrotated page.
    pub fn unrotate_point(self, rotation: Rotation, (u, v): (f32, f32)) -> (f32, f32) {
        let Self { width, height } = self;
        match rotation {
            Rotation::None => (u, v),
            Rotation::Clockwise => (v, height - u),
            Rotation::Half => (width - u, height - v),
            Rotation::CounterClockwise => (width - v, u),
        }
    }

    /// A box `[x0, y0, x1, y1]` of the unrotated page in the turned page.
    pub fn rotate_rect(self, rotation: Rotation, [x0, y0, x1, y1]: [f32; 4]) -> [f32; 4] {
        let (u0, v0) = self.rotate_point(rotation, (x0, y0));
        let (u1, v1) = self.rotate_point(rotation, (x1, y1));
        [u0.min(u1), v0.min(v1), u0.max(u1), v0.max(v1)]
    }
}

/// One character of a page's text layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextChar {
    /// The Unicode scalar.
    pub c: char,
    /// Box as `[x0, y0, x1, y1]` in points, or `None` for generated separators.
    pub rect: Option<[f32; 4]>,
}

/// A search match on one page, indexing that page's text characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SearchHit {
    /// Page of the opened file.
    pub page: u32,
    /// Index of the first matching character.
    pub start: u32,
    /// Number of matching characters.
    pub len: u32,
}

/// One page of a saved document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavePage {
    /// Page of the opened file.
    pub source: u32,
    /// Rotation added by the user on top of the page's own `/Rotate`.
    pub rotation: Rotation,
}

/// A Highlight annotation added on save.
#[derive(Debug, Clone, PartialEq)]
pub struct Markup {
    /// Page of the opened file.
    pub page: u32,
    /// One box per line in points, before the added rotation.
    pub quads: Vec<[f32; 4]>,
    /// Fill color.
    pub color: [u8; 3],
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: PageSize = PageSize {
        width: 100.0,
        height: 200.0,
    };
    const ALL: [Rotation; 4] = [
        Rotation::None,
        Rotation::Clockwise,
        Rotation::Half,
        Rotation::CounterClockwise,
    ];

    #[test]
    fn rotations_compose_and_wrap() {
        assert_eq!(Rotation::None.rotate_left(), Rotation::CounterClockwise);
        assert_eq!(Rotation::CounterClockwise.rotate_right(), Rotation::None);
        assert_eq!(
            Rotation::Clockwise.then(Rotation::Half),
            Rotation::CounterClockwise
        );
        assert_eq!(PAGE.rotated(Rotation::Clockwise).width, 200.0);
        assert_eq!(PAGE.rotated(Rotation::Half), PAGE);
    }

    #[test]
    fn points_round_trip_and_corners_land_inside_the_turned_page() {
        for rotation in ALL {
            let turned = PAGE.rotated(rotation);
            let (u, v) = PAGE.rotate_point(rotation, (10.0, 30.0));
            assert!((0.0..=turned.width).contains(&u) && (0.0..=turned.height).contains(&v));
            let (x, y) = PAGE.unrotate_point(rotation, (u, v));
            assert!(
                (x - 10.0).abs() < 1e-4 && (y - 30.0).abs() < 1e-4,
                "{rotation:?}"
            );
            let [x0, y0, x1, y1] = PAGE.rotate_rect(rotation, [10.0, 20.0, 30.0, 25.0]);
            assert!(x0 < x1 && y0 < y1);
        }
        // The top-left corner goes to the top-right after a clockwise turn.
        assert_eq!(
            PAGE.rotate_point(Rotation::Clockwise, (0.0, 0.0)),
            (200.0, 0.0)
        );
    }
}
