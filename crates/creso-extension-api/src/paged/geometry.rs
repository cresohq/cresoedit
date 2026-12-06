use serde::{Deserialize, Serialize};

use super::{MAX_RENDER_BYTES, MAX_RENDER_SIDE};

/// Rotation the user adds to a page, clockwise in steps of 90°. Serialized as degrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize, Serialize)]
#[serde(try_from = "u16", into = "u16")]
pub enum PageRotation {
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

impl PageRotation {
    /// Rotation in clockwise degrees.
    pub const fn degrees(self) -> u16 {
        match self {
            Self::None => 0,
            Self::Clockwise => 90,
            Self::Half => 180,
            Self::CounterClockwise => 270,
        }
    }

    const fn quarter_turns(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Clockwise => 1,
            Self::Half => 2,
            Self::CounterClockwise => 3,
        }
    }

    const fn from_quarter_turns(turns: u8) -> Self {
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

    /// Whether width and height swap.
    pub const fn swaps_axes(self) -> bool {
        matches!(self, Self::Clockwise | Self::CounterClockwise)
    }
}

impl TryFrom<u16> for PageRotation {
    type Error = String;

    fn try_from(degrees: u16) -> Result<Self, Self::Error> {
        match degrees {
            0 => Ok(Self::None),
            90 => Ok(Self::Clockwise),
            180 => Ok(Self::Half),
            270 => Ok(Self::CounterClockwise),
            other => Err(format!("rotation must be 0, 90, 180, or 270, not {other}")),
        }
    }
}

impl From<PageRotation> for u16 {
    fn from(rotation: PageRotation) -> Self {
        rotation.degrees()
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
    /// Whether both sides are finite, positive and at most 14 400 points (PDF's limit).
    pub fn is_valid(self) -> bool {
        let side = |value: f32| value.is_finite() && value > 0.0 && value <= 14_400.0;
        side(self.width) && side(self.height)
    }

    /// The size after an added rotation.
    #[must_use]
    pub const fn rotated(self, rotation: PageRotation) -> Self {
        if rotation.swaps_axes() {
            Self {
                width: self.height,
                height: self.width,
            }
        } else {
            self
        }
    }
}

/// A tile of the full rotated render, in output pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct RenderClip {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Tile width.
    pub width: u32,
    /// Tile height.
    pub height: u32,
}

impl RenderClip {
    /// Whether the tile is nonempty and inside a `width × height` render.
    pub const fn fits(self, width: u32, height: u32) -> bool {
        self.width > 0
            && self.height > 0
            && self.x < width
            && self.y < height
            && self.width <= width - self.x
            && self.height <= height - self.y
    }
}

/// Byte length of a `width × height` BGRA8 render, or `None` if it breaks a render limit.
pub fn render_buffer_len(width: u32, height: u32) -> Option<u64> {
    if width == 0 || height == 0 || width > MAX_RENDER_SIDE || height > MAX_RENDER_SIDE {
        return None;
    }
    let bytes = u64::from(width) * u64::from(height) * 4;
    (bytes <= MAX_RENDER_BYTES).then_some(bytes)
}

/// Pixel size of a full render of `page` at `scale`, rounded half away from zero.
/// Host and extension both use it, so planned tiles always fit the render.
pub fn render_output_size(page: PageSize, rotation: PageRotation, scale: f32) -> (u32, u32) {
    let size = page.rotated(rotation);
    let pixels = |points: f32| {
        let value = (points * scale).round();
        if value.is_finite() && value >= 1.0 {
            // Saturating float-to-int cast; renders are checked against the limits separately.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "value is finite, positive, and saturates at u32::MAX"
            )]
            let pixels = value as u32;
            pixels
        } else {
            1
        }
    };
    (pixels(size.width), pixels(size.height))
}
