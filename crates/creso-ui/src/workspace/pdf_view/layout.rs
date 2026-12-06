//! Page strip geometry: page frames with gaps, the visible range, tiles, and screen↔page points.
//!
//! Layout units are logical pixels: one PDF point is one pixel at zoom 1. Page points are in the
//! page's displayed orientation (after its own `/Rotate`), before the rotation the user added.

use std::ops::Range;

use creso_extensions::paged_api::{MAX_RENDER_SIDE, PageRotation, PageSize, RenderClip};

/// Space between pages and around the strip.
pub(crate) const PAGE_GAP: f32 = 12.0;
pub(crate) const MIN_ZOOM: f32 = 0.1;
pub(crate) const MAX_ZOOM: f32 = 8.0;
/// Largest tile side requested from the extension (well below the protocol limit).
pub(crate) const TILE_SIDE: u32 = 2048;

/// One page placed in the strip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PageFrame {
    /// Top edge in strip coordinates.
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl PageFrame {
    pub(crate) fn bottom(&self) -> f32 {
        self.top + self.height
    }
}

/// The vertical page strip at one zoom level.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct StripLayout {
    frames: Vec<PageFrame>,
    width: f32,
    height: f32,
}

impl StripLayout {
    /// Places pages (already rotated by the user's rotation) top to bottom at `zoom`.
    pub(crate) fn new(pages: &[PageSize], zoom: f32) -> Self {
        let mut top = PAGE_GAP;
        let mut width: f32 = 0.0;
        let frames = pages
            .iter()
            .map(|page| {
                let frame = PageFrame {
                    top,
                    width: page.width * zoom,
                    height: page.height * zoom,
                };
                top += frame.height + PAGE_GAP;
                width = width.max(frame.width);
                frame
            })
            .collect();
        Self {
            frames,
            width: 2.0f32.mul_add(PAGE_GAP, width),
            height: top,
        }
    }

    #[cfg(test)]
    pub(crate) fn frames(&self) -> &[PageFrame] {
        &self.frames
    }

    pub(crate) fn frame(&self, index: usize) -> Option<PageFrame> {
        self.frames.get(index).copied()
    }

    /// Total strip width including the side gaps.
    #[cfg(test)]
    pub(crate) const fn width(&self) -> f32 {
        self.width
    }

    /// Total strip height including the gaps.
    pub(crate) const fn height(&self) -> f32 {
        self.height
    }

    /// Pages that intersect `[scroll_top, scroll_top + viewport)`.
    pub(crate) fn visible_range(&self, scroll_top: f32, viewport: f32) -> Range<usize> {
        let bottom = scroll_top + viewport.max(0.0);
        let start = self
            .frames
            .partition_point(|frame| frame.bottom() <= scroll_top);
        let end = self.frames.partition_point(|frame| frame.top < bottom);
        start..end.max(start)
    }

    /// `range` grown by `extra` pages on both sides, within the document.
    pub(crate) fn with_margin(&self, range: &Range<usize>, extra: usize) -> Range<usize> {
        range.start.saturating_sub(extra)..(range.end + extra).min(self.frames.len())
    }

    /// The page shown at the vertical middle of the viewport (for the page indicator).
    pub(crate) fn current_page(&self, scroll_top: f32, viewport: f32) -> usize {
        let middle = scroll_top + viewport / 2.0;
        self.frames
            .partition_point(|frame| frame.bottom() + PAGE_GAP / 2.0 <= middle)
            .min(self.frames.len().saturating_sub(1))
    }

    /// Scroll offset that puts the top of page `index` at the top of the viewport.
    pub(crate) fn scroll_to_page(&self, index: usize) -> f32 {
        self.frames
            .get(index)
            .map_or(0.0, |frame| (frame.top - PAGE_GAP).max(0.0))
    }

    /// Left edge of page `index` when the strip is centered in `viewport_width`.
    pub(crate) fn page_left(&self, index: usize, viewport_width: f32) -> f32 {
        let content = self.width.max(viewport_width);
        self.frames
            .get(index)
            .map_or(0.0, |frame| (content - frame.width) / 2.0)
    }

    /// Clamps a scroll offset to the scrollable range.
    pub(crate) fn clamp_scroll(&self, offset: f32, viewport: f32) -> f32 {
        offset.clamp(0.0, (self.height - viewport).max(0.0))
    }

    /// Clamps a horizontal scroll offset.
    pub(crate) fn clamp_scroll_x(&self, offset: f32, viewport_width: f32) -> f32 {
        offset.clamp(0.0, (self.width - viewport_width).max(0.0))
    }
}

/// Zoom that fits the widest page into `viewport_width`.
pub(crate) fn fit_width_zoom(pages: &[PageSize], viewport_width: f32) -> f32 {
    let widest = pages.iter().map(|page| page.width).fold(0.0_f32, f32::max);
    if widest <= 0.0 || viewport_width <= 2.0 * PAGE_GAP {
        return 1.0;
    }
    clamp_zoom(2.0f32.mul_add(-PAGE_GAP, viewport_width) / widest)
}

pub(crate) const fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

/// Splits a `width × height` render into tiles of at most `TILE_SIDE` pixels per side.
/// A page that fits gets a single tile covering it.
pub(crate) fn plan_tiles(width: u32, height: u32) -> Vec<RenderClip> {
    let side = TILE_SIDE.min(MAX_RENDER_SIDE);
    let mut tiles = Vec::new();
    let mut y = 0;
    while y < height {
        let tile_height = side.min(height - y);
        let mut x = 0;
        while x < width {
            let tile_width = side.min(width - x);
            tiles.push(RenderClip {
                x,
                y,
                width: tile_width,
                height: tile_height,
            });
            x += tile_width;
        }
        y += tile_height;
    }
    tiles
}

/// Page point (displayed orientation, before the added rotation) to a point inside the page's
/// frame at `zoom`.
pub(crate) fn page_to_frame(
    page: PageSize,
    rotation: PageRotation,
    zoom: f32,
    (u, v): (f32, f32),
) -> (f32, f32) {
    let (x, y) = match rotation {
        PageRotation::None => (u, v),
        PageRotation::Clockwise => (page.height - v, u),
        PageRotation::Half => (page.width - u, page.height - v),
        PageRotation::CounterClockwise => (v, page.width - u),
    };
    (x * zoom, y * zoom)
}

/// Point inside a page frame at `zoom` back to page points.
pub(crate) fn frame_to_page(
    page: PageSize,
    rotation: PageRotation,
    zoom: f32,
    (x, y): (f32, f32),
) -> (f32, f32) {
    let zoom = if zoom > 0.0 { zoom } else { 1.0 };
    let (x, y) = (x / zoom, y / zoom);
    match rotation {
        PageRotation::None => (x, y),
        PageRotation::Clockwise => (y, page.height - x),
        PageRotation::Half => (page.width - x, page.height - y),
        PageRotation::CounterClockwise => (page.width - y, x),
    }
}

/// A page rectangle `[x0, y0, x1, y1]` to a frame rectangle (normalized).
pub(crate) fn page_rect_to_frame(
    page: PageSize,
    rotation: PageRotation,
    zoom: f32,
    rect: [f32; 4],
) -> [f32; 4] {
    let (a0, b0) = page_to_frame(page, rotation, zoom, (rect[0], rect[1]));
    let (a1, b1) = page_to_frame(page, rotation, zoom, (rect[2], rect[3]));
    [a0.min(a1), b0.min(b1), a0.max(a1), b0.max(b1)]
}

#[cfg(test)]
mod tests;
