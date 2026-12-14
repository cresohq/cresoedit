//! Canvas geometry without GPUI: pages stacked top to bottom at a zoom, scrolling, fitting,
//! the tiles to draw, and window points as page coordinates.
//!
//! Screen units are logical window pixels. Page units are the extension's logical pixels; at
//! zoom 1 one page pixel is one screen pixel. Tiles are cut in device pixels of the page drawn
//! at `zoom × display scale`.

use creso_extensions::editors::{CanvasPoint, PageSize};

/// Space around and between pages, in screen pixels.
pub(crate) const PAGE_GAP: f32 = 16.0;
pub(crate) const MIN_ZOOM: f32 = 0.05;
pub(crate) const MAX_ZOOM: f32 = 16.0;
/// Tile side in device pixels (a 1 MiB BGRA tile).
pub(crate) const TILE_SIDE: u32 = 512;
/// Zoom steps of ⌘+ and ⌘−.
const ZOOM_STEPS: [f32; 17] = [
    0.05, 0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 16.0,
];

/// `value` as a float (exact up to 2^24; larger device sizes round, which only blurs edges).
pub(crate) fn to_f32(value: u32) -> f32 {
    num_traits::cast(value).unwrap_or(f32::MAX)
}

pub(crate) const fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

/// The next zoom step above (`zoom_in`) or below `zoom`.
pub(crate) fn next_zoom(zoom: f32, zoom_in: bool) -> f32 {
    let step = if zoom_in {
        ZOOM_STEPS.iter().find(|step| **step > zoom * 1.001)
    } else {
        ZOOM_STEPS.iter().rev().find(|step| **step < zoom * 0.999)
    };
    step.copied().unwrap_or_else(|| clamp_zoom(zoom))
}

/// The scale tiles are drawn at, in thousandths: zoom times the display's scale factor.
pub(crate) fn scale_milli(zoom: f32, scale_factor: f32) -> u32 {
    let scale = (clamp_zoom(zoom) * scale_factor.max(0.5) * 1000.0).round();
    num_traits::cast::<f32, u32>(scale).unwrap_or(1000).max(10)
}

/// `value × scale / 1000`, rounded up: a page side in device pixels.
fn device_side(value: u32, scale_milli: u32) -> u32 {
    let side = (u64::from(value) * u64::from(scale_milli)).div_ceil(1000);
    u32::try_from(side).unwrap_or(u32::MAX).max(1)
}

/// A rectangle in screen pixels: `[x, y, width, height]`.
pub(crate) type Rect = [f32; 4];

/// One page placed on the canvas, in content coordinates (before scrolling).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// One tile of one page at one scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct TileKey {
    pub(crate) page: u32,
    pub(crate) scale_milli: u32,
    pub(crate) column: u32,
    pub(crate) row: u32,
}

/// A tile to draw: its key, its pixels on the page, and where it goes in content coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlannedTile {
    pub(crate) key: TileKey,
    /// `[x, y, width, height]` in device pixels of the scaled page.
    pub(crate) pixels: [u32; 4],
    pub(crate) content: Rect,
}

/// The pages at one zoom inside a viewport of `viewport` (width, height).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CanvasLayout {
    pages: Vec<PageSize>,
    frames: Vec<Frame>,
    zoom: f32,
    viewport: (f32, f32),
    width: f32,
    height: f32,
}

impl CanvasLayout {
    pub(crate) fn new(pages: &[PageSize], zoom: f32, viewport: (f32, f32)) -> Self {
        let zoom = clamp_zoom(zoom);
        let widest = pages
            .iter()
            .map(|page| to_f32(page.width) * zoom)
            .fold(0.0, f32::max);
        let width = 2.0f32.mul_add(PAGE_GAP, widest).max(viewport.0);
        let mut top = PAGE_GAP;
        let frames = pages
            .iter()
            .map(|page| {
                let (w, h) = (to_f32(page.width) * zoom, to_f32(page.height) * zoom);
                let frame = Frame {
                    left: (width - w) / 2.0,
                    top,
                    width: w,
                    height: h,
                };
                top += h + PAGE_GAP;
                frame
            })
            .collect();
        Self {
            pages: pages.to_vec(),
            frames,
            zoom,
            viewport,
            width,
            height: top.max(viewport.1),
        }
    }

    /// Whether this layout was built for `pages` at `zoom` in `viewport`.
    pub(crate) fn matches(&self, pages: &[PageSize], zoom: f32, viewport: (f32, f32)) -> bool {
        self.zoom.to_bits() == clamp_zoom(zoom).to_bits()
            && self.viewport.0.to_bits() == viewport.0.to_bits()
            && self.viewport.1.to_bits() == viewport.1.to_bits()
            && self.pages == pages
    }

    /// Content size: the scrollable area.
    pub(crate) const fn size(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    pub(crate) fn frames(&self) -> &[Frame] {
        &self.frames
    }

    /// The largest scroll offset in each direction.
    pub(crate) fn max_scroll(&self, viewport: (f32, f32)) -> (f32, f32) {
        (
            (self.width - viewport.0).max(0.0),
            (self.height - viewport.1).max(0.0),
        )
    }

    /// The page whose band (the page and half the gaps around it) holds content height `y`,
    /// or the nearest page.
    fn page_at(&self, y: f32) -> Option<usize> {
        let index = self
            .frames
            .partition_point(|frame| frame.top + frame.height + PAGE_GAP / 2.0 <= y);
        Some(index.min(self.frames.len().checked_sub(1)?))
    }

    /// The page point under content point `(x, y)`; with `page`, relative to that page
    /// (a drag stays on the page it started on).
    pub(crate) fn point_at(&self, x: f32, y: f32, page: Option<u32>) -> Option<CanvasPoint> {
        let index = match page {
            Some(page) => usize::try_from(page).ok()?,
            None => self.page_at(y)?,
        };
        let frame = self.frames.get(index)?;
        Some(CanvasPoint {
            page: u32::try_from(index).ok()?,
            x: (x - frame.left) / self.zoom,
            y: (y - frame.top) / self.zoom,
        })
    }

    /// Where page point `(x, y)` of `page` is in content coordinates.
    pub(crate) fn to_content(&self, page: u32, x: f32, y: f32) -> Option<(f32, f32)> {
        let frame = self.frames.get(usize::try_from(page).ok()?)?;
        Some((
            x.mul_add(self.zoom, frame.left),
            y.mul_add(self.zoom, frame.top),
        ))
    }

    /// The tiles that cover `area` (content coordinates) at `scale_milli`, page by page from the
    /// top, rows then columns.
    pub(crate) fn tiles(&self, area: Rect, scale_milli: u32) -> Vec<PlannedTile> {
        let [ax, ay, aw, ah] = area;
        let first = self.page_at(ay).unwrap_or(0);
        let mut out = Vec::new();
        for (index, frame) in self.frames.iter().enumerate().skip(first) {
            if frame.top >= ay + ah {
                break;
            }
            let (Some(size), Ok(page)) = (self.pages.get(index), u32::try_from(index)) else {
                continue;
            };
            let device = (
                device_side(size.width, scale_milli),
                device_side(size.height, scale_milli),
            );
            // Device pixels per content pixel on this page.
            let per = (
                to_f32(device.0) / frame.width,
                to_f32(device.1) / frame.height,
            );
            let visible = |start: f32, length: f32, origin: f32, ratio: f32, total: u32| {
                let from = ((start - origin) * ratio).max(0.0);
                let to = ((start + length - origin) * ratio).min(to_f32(total));
                (to > from).then(|| {
                    let first = num_traits::cast::<f32, u32>(from).unwrap_or(0) / TILE_SIDE;
                    let last = num_traits::cast::<f32, u32>(to.ceil())
                        .unwrap_or(total)
                        .saturating_sub(1)
                        / TILE_SIDE;
                    first..=last
                })
            };
            let (Some(columns), Some(rows)) = (
                visible(ax, aw, frame.left, per.0, device.0),
                visible(ay, ah, frame.top, per.1, device.1),
            ) else {
                continue;
            };
            for row in rows {
                for column in columns.clone() {
                    let x = column * TILE_SIDE;
                    let y = row * TILE_SIDE;
                    let pixels = [
                        x,
                        y,
                        TILE_SIDE.min(device.0 - x),
                        TILE_SIDE.min(device.1 - y),
                    ];
                    out.push(PlannedTile {
                        key: TileKey {
                            page,
                            scale_milli,
                            column,
                            row,
                        },
                        pixels,
                        content: [
                            frame.left + to_f32(x) / per.0,
                            frame.top + to_f32(y) / per.1,
                            to_f32(pixels[2]) / per.0,
                            to_f32(pixels[3]) / per.1,
                        ],
                    });
                }
            }
        }
        out
    }

    /// Where tile `key` goes in content coordinates, also for a scale other than the current
    /// one (a stand-in stretched until the current tiles arrive).
    pub(crate) fn tile_content(&self, key: TileKey) -> Option<Rect> {
        let index = usize::try_from(key.page).ok()?;
        let (frame, size) = (self.frames.get(index)?, self.pages.get(index)?);
        let device = (
            device_side(size.width, key.scale_milli),
            device_side(size.height, key.scale_milli),
        );
        let (x, y) = (
            key.column.checked_mul(TILE_SIDE)?,
            key.row.checked_mul(TILE_SIDE)?,
        );
        if x >= device.0 || y >= device.1 {
            return None;
        }
        let per = (
            to_f32(device.0) / frame.width,
            to_f32(device.1) / frame.height,
        );
        Some([
            frame.left + to_f32(x) / per.0,
            frame.top + to_f32(y) / per.1,
            to_f32(TILE_SIDE.min(device.0 - x)) / per.0,
            to_f32(TILE_SIDE.min(device.1 - y)) / per.1,
        ])
    }

    /// The tiles of page `page` at `scale_milli` that touch `region` (page coordinates).
    pub(crate) fn tiles_in_region(
        &self,
        page: u32,
        region: [f32; 4],
        scale_milli: u32,
    ) -> Vec<TileKey> {
        let Some(frame) = usize::try_from(page)
            .ok()
            .and_then(|index| self.frames.get(index))
        else {
            return Vec::new();
        };
        let [x, y, w, h] = region;
        // At least a sliver, so an empty region still redraws the tile it sits on.
        let area = [
            x.mul_add(self.zoom, frame.left),
            y.mul_add(self.zoom, frame.top),
            (w * self.zoom).max(0.01),
            (h * self.zoom).max(0.01),
        ];
        self.tiles(area, scale_milli)
            .into_iter()
            .filter(|tile| tile.key.page == page)
            .map(|tile| tile.key)
            .collect()
    }
}

/// Zoom that fits the widest page into `viewport_width`.
pub(crate) fn fit_width_zoom(pages: &[PageSize], viewport_width: f32) -> f32 {
    let widest = pages
        .iter()
        .map(|page| page.width)
        .max()
        .unwrap_or(1)
        .max(1);
    clamp_zoom(2.0f32.mul_add(-PAGE_GAP, viewport_width).max(1.0) / to_f32(widest))
}

/// Zoom that fits the largest page into the viewport in both directions.
pub(crate) fn fit_page_zoom(pages: &[PageSize], viewport: (f32, f32)) -> f32 {
    let tallest = pages
        .iter()
        .map(|page| page.height)
        .max()
        .unwrap_or(1)
        .max(1);
    let by_height = 2.0f32.mul_add(-PAGE_GAP, viewport.1).max(1.0) / to_f32(tallest);
    clamp_zoom(fit_width_zoom(pages, viewport.0).min(by_height))
}

#[cfg(test)]
mod tests;
