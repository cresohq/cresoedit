//! Canvas editors: `surface = "canvas"` in `[[editors]]`. The package draws pictures, not rows.
//!
//! - [`super::method::OPEN`] and [`super::method::RELOAD`] answer with a [`super::Layout`]
//!   whose [`super::Layout::canvas`] gives the document size in logical pixels, as one page or
//!   as several pages that the host stacks from top to bottom. A canvas layout has no columns.
//! - [`super::method::TILE`] with [`TileParams`]: draw one rectangle of a page at a scale and
//!   write its pixels to [`TileParams::path`], as PNG or as raw RGBA, at most
//!   [`MAX_TILE_BYTES`]. Answer with a [`Tile`] that names the format. The host asks only for
//!   tiles on screen and a screen ahead, caches a bounded number per tab, and never waits for
//!   an answer while drawing.
//! - Clicks, drags and releases arrive as [`super::Input::Pointer`] in page coordinates. Keys,
//!   typed text, toolbar commands, clipboard and undo arrive as for grid editors; the host keeps
//!   scrolling and zooming to itself.
//! - An [`super::Effect`] can name regions to draw again ([`CanvasUpdate::redraw`], or
//!   [`super::Changed::All`] for everything), a new size (through its layout), the dirty flag,
//!   and [`Overlay`] shapes the host draws above the tiles, for selections and handles that
//!   follow the pointer without a tile round trip, and a region to scroll into view
//!   ([`CanvasUpdate::reveal`]). Inputs carry the page in the middle of the view
//!   ([`super::InputParams::view_page`]).
//!
//! Saving, reloading, conflict checks and recovery work as for grid editors.

use serde::{Deserialize, Serialize};

use super::Tone;

/// Largest tile file in bytes.
pub const MAX_TILE_BYTES: u64 = 4 * 1024 * 1024;
/// Largest tile side in pixels the host asks for (`1024 × 1024` RGBA is [`MAX_TILE_BYTES`]).
pub const MAX_TILE_SIDE: u32 = 1024;
/// Largest page side in logical pixels.
pub const MAX_SIDE: u32 = 1 << 20;
/// Most pages of a canvas.
pub const MAX_PAGES: usize = 10_000;
/// Most overlay shapes at once.
pub const MAX_OVERLAYS: usize = 512;
/// Most regions in one [`CanvasUpdate::redraw`]; send [`super::Changed::All`] for more.
pub const MAX_REDRAW: usize = 256;
/// Longest overlay label in bytes.
pub const MAX_LABEL: usize = 256;

/// What an editor tab shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Surface {
    /// Rows and columns of text ([`super::method::ROWS`]).
    #[default]
    Grid,
    /// Pictures drawn as tiles ([`super::method::TILE`]).
    Canvas,
}

/// The size of a page in logical pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PageSize {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// The size of a canvas document: one page of `width × height`, or the listed `pages`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Canvas {
    /// Width of a single-page document; leave `0` when listing `pages`.
    #[serde(default)]
    pub width: u32,
    /// Height of a single-page document; leave `0` when listing `pages`.
    #[serde(default)]
    pub height: u32,
    /// Pages from top to bottom, at most [`MAX_PAGES`]. Empty for a single page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<PageSize>,
}

impl Canvas {
    /// A single page of `width × height` logical pixels.
    pub const fn single(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pages: Vec::new(),
        }
    }

    /// The pages from top to bottom.
    pub fn page_sizes(&self) -> Vec<PageSize> {
        if self.pages.is_empty() {
            vec![PageSize {
                width: self.width,
                height: self.height,
            }]
        } else {
            self.pages.clone()
        }
    }

    /// Checks the limits of this canvas.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        let valid = |page: &PageSize| {
            (1..=MAX_SIDE).contains(&page.width) && (1..=MAX_SIDE).contains(&page.height)
        };
        if self.pages.is_empty() {
            return if valid(&PageSize {
                width: self.width,
                height: self.height,
            }) {
                Ok(())
            } else {
                Err("invalid canvas size")
            };
        }
        if self.width != 0 || self.height != 0 {
            return Err("a canvas has either a size or pages");
        }
        if self.pages.len() > MAX_PAGES {
            return Err("too many pages");
        }
        if self.pages.iter().all(valid) {
            Ok(())
        } else {
            Err("invalid page size")
        }
    }
}

/// Parameters of [`super::method::TILE`]: draw page `page` at `scale` and write the rectangle
/// `x, y, width, height` of that picture (in its pixels, so the whole page is
/// `page width × scale` pixels wide) to `path`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct TileParams {
    /// Page index from the top (`0` for a single page).
    pub page: u32,
    /// Pixels per logical pixel: the zoom times the display's scale factor.
    pub scale: f32,
    /// Left edge in pixels of the scaled page.
    pub x: u32,
    /// Top edge in pixels of the scaled page.
    pub y: u32,
    /// Width in pixels, at most [`MAX_TILE_SIDE`].
    pub width: u32,
    /// Height in pixels, at most [`MAX_TILE_SIDE`].
    pub height: u32,
    /// File to write, owned by the host. Create or replace it; the host deletes it.
    pub path: String,
}

/// Answer to [`super::method::TILE`]: the format written to [`TileParams::path`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Tile {
    /// How the pixels are stored.
    pub format: TileFormat,
}

/// How tile pixels are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TileFormat {
    /// A PNG image of exactly the requested size.
    Png,
    /// `width × height × 4` bytes, row by row from the top, red, green, blue and alpha
    /// (not premultiplied).
    Rgba,
}

/// A point on a page in logical pixels. Outside the page during a drag that left it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CanvasPoint {
    /// Page index from the top: the page under the pointer, or the nearest one.
    #[serde(default)]
    pub page: u32,
    /// Distance from the page's left edge.
    pub x: f32,
    /// Distance from the page's top edge.
    pub y: f32,
}

/// What the pointer did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PointerAction {
    /// The left button went down.
    Down,
    /// The pointer moved with the button held; points stay on the page of the press.
    Drag,
    /// The button went up.
    Up,
}

/// A rectangle on a page in logical pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Region {
    /// Page index from the top.
    #[serde(default)]
    pub page: u32,
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

/// Largest distance from a page's corner an overlay or region may name, in logical pixels.
pub const MAX_COORDINATE: f32 = 4_194_304.0;

fn bounded(value: f32) -> bool {
    value.is_finite() && value.abs() <= MAX_COORDINATE
}

impl Region {
    fn valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .into_iter()
            .all(bounded)
            && self.width >= 0.0
            && self.height >= 0.0
    }
}

/// A shape the host draws above the tiles in a theme color.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "shape", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Overlay {
    /// A rectangle outline, or a translucent fill with an outline.
    Rect {
        /// Where it is.
        #[serde(flatten)]
        region: Region,
        /// Its color.
        tone: Tone,
        /// Fills the rectangle translucently.
        #[serde(default)]
        filled: bool,
    },
    /// A straight line from `from` to `to`, both `[x, y]`.
    Line {
        /// Page index from the top.
        #[serde(default)]
        page: u32,
        /// Start.
        from: [f32; 2],
        /// End.
        to: [f32; 2],
        /// Its color.
        tone: Tone,
    },
    /// A one-line text label whose top-left corner is at `x, y`.
    Label {
        /// Page index from the top.
        #[serde(default)]
        page: u32,
        /// Left edge.
        x: f32,
        /// Top edge.
        y: f32,
        /// The text, at most [`MAX_LABEL`] bytes.
        text: String,
        /// Its color.
        tone: Tone,
    },
}

impl Overlay {
    fn valid(&self) -> bool {
        match self {
            Self::Rect { region, .. } => region.valid(),
            Self::Line { from, to, .. } => from.iter().chain(to).all(|value| bounded(*value)),
            Self::Label { x, y, text, .. } => {
                bounded(*x)
                    && bounded(*y)
                    && text.len() <= MAX_LABEL
                    && !text.contains(['\n', '\r'])
            }
        }
    }
}

// Coordinates come from JSON (which has no NaN) or from host math on finite values, and the
// validators reject non-finite ones, so equality is reflexive.
impl Eq for TileParams {}
impl Eq for CanvasPoint {}
impl Eq for Region {}
impl Eq for Overlay {}
impl Eq for CanvasUpdate {}

/// What changed on a canvas, in an [`super::Effect`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct CanvasUpdate {
    /// Regions whose tiles the host asks for again. Shown as they were until the new tiles
    /// arrive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redraw: Vec<Region>,
    /// Replaces every overlay shape; `None` keeps them, an empty list clears them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlays: Option<Vec<Overlay>>,
    /// With replacement overlays, request [`super::Input::Select`] when the middle
    /// page changes. Reply with overlays only and keep this set while needed.
    /// Ignored without replacement overlays. Since API 1.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub view_events: bool,
    /// Scrolls the view so this region is visible, for example a search match or the top of a
    /// page. Nothing moves when it is already in view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reveal: Option<Region>,
}

impl CanvasUpdate {
    /// Checks the limits of this update.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.redraw.len() > MAX_REDRAW || !self.redraw.iter().all(Region::valid) {
            return Err("invalid redraw regions");
        }
        if self.reveal.is_some_and(|region| !region.valid()) {
            return Err("invalid reveal region");
        }
        match &self.overlays {
            Some(overlays) if overlays.len() > MAX_OVERLAYS => Err("too many overlays"),
            Some(overlays) if !overlays.iter().all(Overlay::valid) => Err("invalid overlay"),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
