use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Most annotations one save may add.
pub const MAX_MARKUP: usize = 4096;
/// Most quads in one highlight.
pub const MAX_HIGHLIGHT_QUADS: usize = 1024;

/// An opaque annotation color, written as `#RRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MarkupColor(pub [u8; 3]);

impl MarkupColor {
    /// Parses `#RRGGBB`.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |range| u8::from_str_radix(hex.get(range)?, 16).ok();
        Some(Self([channel(0..2)?, channel(2..4)?, channel(4..6)?]))
    }
}

impl fmt::Display for MarkupColor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [red, green, blue] = self.0;
        write!(formatter, "#{red:02X}{green:02X}{blue:02X}")
    }
}

impl Serialize for MarkupColor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for MarkupColor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("expected a #RRGGBB color"))
    }
}

/// An annotation added on save.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Markup {
    /// A standard PDF Highlight annotation.
    Highlight {
        /// Source page of the opened snapshot.
        page: u32,
        /// One `[x0, y0, x1, y1]` box per line in points, in the page's orientation before the
        /// added rotation.
        quads: Vec<[f32; 4]>,
        /// Fill color.
        color: MarkupColor,
    },
}

impl Markup {
    /// Source page the annotation belongs to.
    pub const fn page(&self) -> u32 {
        match self {
            Self::Highlight { page, .. } => *page,
        }
    }

    /// Whether the annotation lies on an existing page and its boxes are finite and nonempty.
    pub fn is_valid(&self, page_count: u32) -> bool {
        match self {
            Self::Highlight { page, quads, .. } => {
                *page < page_count
                    && !quads.is_empty()
                    && quads.len() <= MAX_HIGHLIGHT_QUADS
                    && quads.iter().all(|[x0, y0, x1, y1]| {
                        [x0, y0, x1, y1].iter().all(|value| value.is_finite()) && x1 > x0 && y1 > y0
                    })
            }
        }
    }
}
