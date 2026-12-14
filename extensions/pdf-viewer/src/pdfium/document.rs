//! One open document in PDFium: page sizes, renders, and the text layer.

use std::path::Path;

use pdfium_render::prelude::{
    PdfBitmap, PdfBitmapFormat, PdfColor, PdfDocument, PdfPage, PdfPageRenderRotation,
    PdfRenderConfig, Pdfium, PdfiumError, PdfiumInternalError,
};

use super::coords::PageBox;
use super::text::{self, RawChar};
use crate::model::{Markup, PageSize, Rotation, SavePage, TextChar};
use crate::pdf::{Clip, Engine, Pdf};

/// Opens documents with a bound PDFium that lives as long as the process.
#[derive(Clone, Copy)]
pub struct PdfiumEngine {
    pdfium: &'static Pdfium,
}

impl std::fmt::Debug for PdfiumEngine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PdfiumEngine")
            .finish_non_exhaustive()
    }
}

impl PdfiumEngine {
    /// An engine for `pdfium`.
    pub const fn new(pdfium: &'static Pdfium) -> Self {
        Self { pdfium }
    }
}

impl Engine for PdfiumEngine {
    fn open(&self, path: &Path) -> Result<Box<dyn Pdf>, String> {
        // A private copy, so a save can replace the file while this document reads from it.
        let mut snapshot = tempfile::Builder::new()
            .prefix("creso-pdf-")
            .suffix(".pdf")
            .tempfile()
            .map_err(|error| format!("Could not open the PDF: {error}"))?;
        let mut file = std::fs::File::open(path)
            .map_err(|error| format!("Could not open the PDF: {error}"))?;
        std::io::copy(&mut file, snapshot.as_file_mut())
            .map_err(|error| format!("Could not open the PDF: {error}"))?;
        let document = self
            .pdfium
            .load_pdf_from_file(snapshot.path(), None)
            .map_err(|error| open_error(&error))?;
        let pages = document
            .pages()
            .iter()
            .map(|page| PageSize {
                width: page.width().value,
                height: page.height().value,
            })
            .collect::<Vec<_>>();
        if pages.is_empty() {
            return Err("This PDF has no pages".into());
        }
        if !pages.iter().all(|page| valid_size(*page)) {
            return Err("This PDF has a page of an unsupported size".into());
        }
        Ok(Box::new(PdfiumDocument {
            pdfium: self.pdfium,
            document,
            pages,
            snapshot,
        }))
    }
}

/// Whether both sides are finite, positive and at most 14 400 points (PDF's limit).
fn valid_size(page: PageSize) -> bool {
    let side = |value: f32| value.is_finite() && value > 0.0 && value <= 14_400.0;
    side(page.width) && side(page.height)
}

/// An open document read from its snapshot. The document is declared first so it closes before
/// the snapshot file is removed.
struct PdfiumDocument {
    pdfium: &'static Pdfium,
    document: PdfDocument<'static>,
    pages: Vec<PageSize>,
    snapshot: tempfile::NamedTempFile,
}

impl PdfiumDocument {
    fn page(&self, index: u32) -> Result<PdfPage<'_>, String> {
        let index = i32::try_from(index).map_err(|_| "This page does not exist")?;
        self.document
            .pages()
            .get(index)
            .map_err(|_| "This page does not exist".into())
    }
}

impl Pdf for PdfiumDocument {
    fn pages(&self) -> &[PageSize] {
        &self.pages
    }

    fn text(&self, index: u32) -> Result<Vec<TextChar>, String> {
        let page = self.page(index)?;
        let page_box = page_box(&page)?;
        let text = page
            .text()
            .map_err(|error| format!("Could not read the text: {error}"))?;
        let chars = text.chars();
        let raw = chars
            .iter()
            .map(|entry| {
                let rect = entry.loose_bounds().ok().map(|rect| {
                    page_box.rect_to_display([
                        rect.left().value,
                        rect.bottom().value,
                        rect.right().value,
                        rect.top().value,
                    ])
                });
                RawChar {
                    value: entry.unicode_value(),
                    generated: entry.is_generated().unwrap_or(false),
                    rect,
                }
            })
            .collect::<Vec<_>>();
        Ok(text::assemble(raw))
    }

    fn render(&self, index: u32, rotation: Rotation, clip: Clip) -> Result<Vec<u8>, String> {
        let page = self.page(index)?;
        let fits = clip.width > 0
            && clip.height > 0
            && clip.x < clip.full.0
            && clip.y < clip.full.1
            && clip.width <= clip.full.0 - clip.x
            && clip.height <= clip.full.1 - clip.y;
        if !fits {
            return Err("Invalid tile".into());
        }
        // `pdfium-render` turns on `FPDF_REVERSE_BYTE_ORDER` by default, so PDFium writes RGBA
        // into the BGRA bitmap: the byte order a tile wants.
        let config = PdfRenderConfig::new()
            .set_fixed_size(to_i32(clip.full.0)?, to_i32(clip.full.1)?)
            .set_origin(-to_i32(clip.x)?, -to_i32(clip.y)?)
            .rotate(pdfium_rotation(rotation), false)
            .set_format(PdfBitmapFormat::BGRA)
            .set_clear_color(PdfColor::WHITE)
            .render_annotations(true)
            .render_form_data(true);
        let mut bitmap = PdfBitmap::empty(
            to_i32(clip.width)?,
            to_i32(clip.height)?,
            PdfBitmapFormat::BGRA,
        )
        .map_err(|error| format!("Could not allocate the page: {error}"))?;
        page.render_into_bitmap_with_config(&mut bitmap, &config)
            .map_err(|error| format!("Could not render the page: {error}"))?;
        let mut pixels = bitmap.as_raw_bytes();
        // Every pixel must be opaque; PDFium leaves alpha unspecified in places.
        for alpha in pixels.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        Ok(pixels)
    }

    fn save(&self, output: &Path, pages: &[SavePage], markup: &[Markup]) -> Result<(), String> {
        super::save::save(self.pdfium, self.snapshot.path(), output, pages, markup)
    }
}

/// The page's visible box (`CropBox` within `MediaBox`) and `/Rotate`.
pub(super) fn page_box(page: &PdfPage<'_>) -> Result<PageBox, String> {
    let boundaries = page.boundaries();
    let media = boundaries
        .media()
        .map_err(|error| format!("Invalid page box: {error}"))?
        .bounds;
    let visible = boundaries.crop().map_or(media, |crop| crop.bounds);
    Ok(PageBox {
        left: visible.left().value.max(media.left().value),
        bottom: visible.bottom().value.max(media.bottom().value),
        right: visible.right().value.min(media.right().value),
        top: visible.top().value.min(media.top().value),
        rotate: page_rotation(page),
    })
}

/// The page's own `/Rotate`.
pub(super) fn page_rotation(page: &PdfPage<'_>) -> Rotation {
    match page.rotation().unwrap_or(PdfPageRenderRotation::None) {
        PdfPageRenderRotation::None => Rotation::None,
        PdfPageRenderRotation::Degrees90 => Rotation::Clockwise,
        PdfPageRenderRotation::Degrees180 => Rotation::Half,
        PdfPageRenderRotation::Degrees270 => Rotation::CounterClockwise,
    }
}

pub(super) const fn pdfium_rotation(rotation: Rotation) -> PdfPageRenderRotation {
    match rotation {
        Rotation::None => PdfPageRenderRotation::None,
        Rotation::Clockwise => PdfPageRenderRotation::Degrees90,
        Rotation::Half => PdfPageRenderRotation::Degrees180,
        Rotation::CounterClockwise => PdfPageRenderRotation::Degrees270,
    }
}

fn to_i32(value: u32) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| "The page is too large to render".into())
}

fn open_error(error: &PdfiumError) -> String {
    match error {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            "This PDF is password-protected, which is not supported yet".into()
        }
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FormatError) => {
            "This file is not a valid PDF".into()
        }
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::SecurityError) => {
            "This PDF uses an unsupported security handler".into()
        }
        other => format!("Could not open the PDF: {other}"),
    }
}
