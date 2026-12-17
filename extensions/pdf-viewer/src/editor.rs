//! One open PDF in a canvas editor tab: pages as a canvas, tiles, edits, saving and recovery.
//!
//! The document is read from a private copy of the file taken when it opened. Edits stay on
//! top of that copy, also after a save, so Undo works across saves and every save writes the
//! same result from the same source. Unsaved highlights are drawn into the tiles in their
//! color; selection, search matches and handles are host-drawn overlays.

mod find;
mod input;
mod overlays;
mod save;
mod tools;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use creso_extension_api::editors::{
    Canvas, Changed, Effect, Layout, MAX_SIDE, Region, RestoreParams, RestoreStep, Tile,
    TileFormat, TileParams,
};

use crate::edits::{Edit, EditModel, HighlightColor};
use crate::model::{PageSize, TextChar};
use crate::pdf::{Clip, Engine, Pdf};
use crate::search::SearchCursor;
use crate::selection::Selection;

/// Format of the recovery journal's contexts (serialized [`Edit`]s).
pub const RECOVERY_FORMAT: &str = "creso.pdf-viewer.edits/1";
/// Most pages whose text layer is kept.
const TEXT_CACHE_PAGES: usize = 256;

/// One open document.
pub struct PdfEditor {
    path: PathBuf,
    pdf: Box<dyn Pdf>,
    edits: EditModel,
    text: HashMap<u32, Rc<Vec<TextChar>>>,
    selection: Option<Selection>,
    dragging: bool,
    selected_pages: BTreeSet<usize>,
    selected_highlight: Option<u64>,
    color: HighlightColor,
    search: SearchCursor,
    match_case: bool,
    recovery: bool,
    /// The page in the middle of the view at the last input.
    view_page: usize,
}

impl std::fmt::Debug for PdfEditor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PdfEditor")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl PdfEditor {
    /// Opens `path`.
    ///
    /// # Errors
    /// A user-facing message.
    pub fn open(engine: &dyn Engine, path: &Path, recovery: bool) -> Result<Self, String> {
        let pdf = engine.open(path)?;
        if pdf.pages().is_empty() {
            return Err("This PDF has no pages".into());
        }
        Ok(Self {
            path: path.to_path_buf(),
            edits: EditModel::new(pdf.pages().len()),
            pdf,
            text: HashMap::new(),
            selection: None,
            dragging: false,
            selected_pages: BTreeSet::new(),
            selected_highlight: None,
            color: HighlightColor::default(),
            search: SearchCursor::default(),
            match_case: false,
            recovery,
            view_page: 0,
        })
    }

    /// Reads the file again (it changed on disk and has no unsaved changes).
    ///
    /// # Errors
    /// A user-facing message; the open document stays as it was.
    pub fn reload(&mut self, engine: &dyn Engine) -> Result<Layout, String> {
        let fresh = Self::open(engine, &self.path, self.recovery)?;
        *self = Self {
            color: self.color,
            match_case: self.match_case,
            ..fresh
        };
        Ok(self.layout())
    }

    /// Source size of display page `index`, turned by its added rotation.
    fn display_size(&self, index: usize) -> Option<PageSize> {
        let entry = self.edits.pages().get(index)?;
        let size = self.pdf.pages().get(usize::try_from(entry.source).ok()?)?;
        Some(size.rotated(entry.rotation))
    }

    /// The canvas size of a display page in logical pixels (one per point).
    fn canvas_size(size: PageSize) -> (u32, u32) {
        let pixels = |points: f32| round_u32(points).clamp(1, MAX_SIDE);
        (pixels(size.width), pixels(size.height))
    }

    /// Logical pixels per point of display page `index`, along x and y.
    fn canvas_scale(&self, index: usize) -> Option<(f32, f32)> {
        let size = self.display_size(index)?;
        let (width, height) = Self::canvas_size(size);
        Some((to_f32(width) / size.width, to_f32(height) / size.height))
    }

    /// A box in source page points of display page `index` as a canvas region.
    pub(crate) fn region(&self, index: usize, rect: [f32; 4]) -> Option<Region> {
        let entry = self.edits.pages().get(index)?;
        let size = self.pdf.pages().get(usize::try_from(entry.source).ok()?)?;
        let (sx, sy) = self.canvas_scale(index)?;
        let [x0, y0, x1, y1] = size.rotate_rect(entry.rotation, rect);
        Some(Region {
            page: u32::try_from(index).ok()?,
            x: x0 * sx,
            y: y0 * sy,
            width: (x1 - x0) * sx,
            height: (y1 - y0) * sy,
        })
    }

    /// The whole of display page `index` as a canvas region.
    fn page_region(&self, index: usize) -> Option<Region> {
        let (width, height) = Self::canvas_size(self.display_size(index)?);
        Some(Region {
            page: u32::try_from(index).ok()?,
            x: 0.0,
            y: 0.0,
            width: to_f32(width),
            height: to_f32(height),
        })
    }

    /// A canvas point of display page `index` in source page points.
    fn source_point(&self, index: usize, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let entry = self.edits.pages().get(index)?;
        let size = self.pdf.pages().get(usize::try_from(entry.source).ok()?)?;
        let (sx, sy) = self.canvas_scale(index)?;
        Some(size.unrotate_point(entry.rotation, (x / sx, y / sy)))
    }

    /// Document size, tools and status.
    pub fn layout(&self) -> Layout {
        let pages = (0..self.edits.pages().len())
            .filter_map(|index| self.display_size(index))
            .map(|size| {
                let (width, height) = Self::canvas_size(size);
                creso_extension_api::editors::PageSize { width, height }
            })
            .collect();
        Layout {
            recovery_format: self.recovery.then(|| RECOVERY_FORMAT.to_owned()),
            canvas: Some(Canvas {
                pages,
                ..Canvas::default()
            }),
            toolbar: self.toolbar(),
            status: Some(self.status()),
            dirty: self.edits.is_dirty(),
            ..Layout::default()
        }
    }

    fn status(&self) -> String {
        let count = self.edits.pages().len();
        let mut status = if count == 1 {
            "1 page".to_owned()
        } else {
            format!("{count} pages")
        };
        if !self.selected_pages.is_empty() {
            let list: Vec<String> = self
                .selected_pages
                .iter()
                .take(8)
                .map(|index| (index + 1).to_string())
                .collect();
            let more = if self.selected_pages.len() > 8 {
                ", …"
            } else {
                ""
            };
            status = format!("{status} · selected: {}{more}", list.join(", "));
        }
        status
    }

    /// The text layer of a source page, read once.
    fn text_of(&mut self, source: u32) -> Result<Rc<Vec<TextChar>>, String> {
        if let Some(chars) = self.text.get(&source) {
            return Ok(Rc::clone(chars));
        }
        let chars = Rc::new(self.pdf.text(source)?);
        if self.text.len() >= TEXT_CACHE_PAGES {
            self.text.clear();
        }
        self.text.insert(source, Rc::clone(&chars));
        Ok(chars)
    }

    /// The selected range of every display page that `wanted` accepts, with that page's text
    /// (read as needed, so a cache eviction never loses a page). A page whose text cannot be
    /// read is left out and its error passed to `failed`.
    pub(crate) fn selection_texts(
        &mut self,
        selection: Selection,
        wanted: impl Fn(usize) -> bool,
        mut failed: impl FnMut(String),
    ) -> Vec<(usize, std::ops::Range<usize>, Rc<Vec<TextChar>>)> {
        let (start, end) = selection.ordered();
        let mut out = Vec::new();
        for page in (start.page..=end.page).filter(|page| wanted(*page)) {
            let Some(source) = self.edits.pages().get(page).map(|entry| entry.source) else {
                continue;
            };
            let chars = match self.text_of(source) {
                Ok(chars) => chars,
                Err(error) => {
                    failed(error);
                    continue;
                }
            };
            let range = selection.page_range(page, chars.len());
            if !range.is_empty() {
                out.push((page, range, chars));
            }
        }
        out
    }

    /// Draws a tile: the page from the file, then the unsaved highlights on it.
    ///
    /// # Errors
    /// A user-facing message.
    pub fn tile(&self, params: &TileParams) -> Result<(Tile, Vec<u8>), String> {
        let index = usize::try_from(params.page).map_err(|_| "This page does not exist")?;
        let entry = *self
            .edits
            .pages()
            .get(index)
            .ok_or("This page does not exist")?;
        let size = self.display_size(index).ok_or("This page does not exist")?;
        let (width, height) = Self::canvas_size(size);
        // The host sizes pages as `side × scale` rounded up, with the scale in thousandths.
        let milli = u64::from(round_u32_f64(f64::from(params.scale) * 1000.0).max(1));
        let full_side = |side: u32, end: u32| {
            let pixels = (u64::from(side) * milli).div_ceil(1000);
            u32::try_from(pixels).unwrap_or(u32::MAX).max(end)
        };
        let clip = Clip {
            full: (
                full_side(width, params.x.saturating_add(params.width)),
                full_side(height, params.y.saturating_add(params.height)),
            ),
            x: params.x,
            y: params.y,
            width: params.width,
            height: params.height,
        };
        let mut pixels = self.pdf.render(entry.source, entry.rotation, clip)?;
        let expected = u64::from(params.width) * u64::from(params.height) * 4;
        if u64::try_from(pixels.len()).ok() != Some(expected) {
            return Err("The PDF library returned an unexpected bitmap".into());
        }
        for highlight in self.edits.highlights_on(entry.source) {
            for quad in &highlight.quads {
                if let Some(region) = self.region(index, *quad) {
                    blend(&mut pixels, params, region, highlight.color.rgb());
                }
            }
        }
        Ok((
            Tile {
                format: TileFormat::Rgba,
            },
            pixels,
        ))
    }

    /// Applies `edit`, clears the selections that no longer fit and redraws everything.
    pub(crate) fn after_edit(&mut self) -> Effect {
        self.selection = None;
        self.selected_highlight = None;
        let count = self.edits.pages().len();
        self.selected_pages.retain(|index| *index < count);
        Effect {
            changed: Changed::All,
            canvas: Some(self.canvas_update(None)),
            layout: Some(self.layout()),
            dirty: Some(self.edits.is_dirty()),
            ..Effect::default()
        }
    }

    /// Replays recovered edits on the freshly opened original.
    ///
    /// # Errors
    /// Names an edit that cannot be applied; the handle is then discarded.
    pub fn restore(&mut self, batch: RestoreParams) -> Result<Layout, String> {
        for step in batch.steps {
            match step {
                RestoreStep::Saved { path } => {
                    if let Some(path) = path {
                        self.path = PathBuf::from(path);
                    }
                    self.edits.mark_saved();
                }
                RestoreStep::Edit { context, .. } => {
                    let edit: Edit = serde_json::from_value(context)
                        .map_err(|error| format!("Unknown PDF edit: {error}"))?;
                    self.edits
                        .apply(&edit)
                        .map_err(|_| "Could not restore a PDF edit".to_owned())?;
                }
            }
        }
        self.after_edit();
        Ok(self.layout())
    }

    /// The display index used by page tools: the selected pages, else the page in view.
    fn target_pages(&self) -> Vec<usize> {
        if self.selected_pages.is_empty() {
            vec![
                self.view_page
                    .min(self.edits.pages().len().saturating_sub(1)),
            ]
        } else {
            self.selected_pages.iter().copied().collect()
        }
    }
}

/// Multiplies the pixels of `region` (canvas logical pixels) inside the tile with `color`, the
/// way a highlighter darkens what is under it.
fn blend(pixels: &mut [u8], params: &TileParams, region: Region, color: [u8; 3]) {
    let scale = params.scale;
    let span = |start: f32, length: f32, offset: u32, size: u32| {
        let from = start.mul_add(scale, -to_f32(offset)).floor().max(0.0);
        let to = (start + length)
            .mul_add(scale, -to_f32(offset))
            .ceil()
            .min(to_f32(size));
        (round_u32(from), round_u32(to))
    };
    let (x0, x1) = span(region.x, region.width, params.x, params.width);
    let (y0, y1) = span(region.y, region.height, params.y, params.height);
    let stride = usize::try_from(params.width).unwrap_or(0) * 4;
    for y in y0..y1 {
        let row = usize::try_from(y)
            .unwrap_or(usize::MAX)
            .saturating_mul(stride);
        for x in x0..x1 {
            let at = row.saturating_add(usize::try_from(x).unwrap_or(usize::MAX) * 4);
            if let Some(pixel) = pixels.get_mut(at..at.saturating_add(3)) {
                for (channel, tint) in pixel.iter_mut().zip(color) {
                    *channel = u8::try_from(u16::from(*channel) * u16::from(tint) / 255)
                        .unwrap_or(u8::MAX);
                }
            }
        }
    }
}

/// `value` rounded to the nearest whole number, saturating at the `u32` range.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the u32 range first"
)]
const fn round_u32(value: f32) -> u32 {
    if value.is_finite() {
        value.round().clamp(0.0, 4_294_967_040.0) as u32
    } else {
        0
    }
}

/// [`round_u32`] for `f64`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the u32 range first"
)]
fn round_u32_f64(value: f64) -> u32 {
    if value.is_finite() {
        value.round().clamp(0.0, f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

/// A pixel count as `f32` (exact up to 2^24, plenty for page sides and tiles).
#[expect(
    clippy::cast_precision_loss,
    reason = "page sides and tile offsets stay far below 2^24"
)]
const fn to_f32(value: u32) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests;
