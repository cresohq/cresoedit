//! The open document: page sizes, renders, text, and search.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};

use creso_extension_api::paged::{
    PageRotation, PageSize, PagedRequest, PagedResponse, RenderClip, SearchHit, TextChar,
    render_buffer_len, render_output_size,
};
use pdfium_render::prelude::{
    PdfBitmap, PdfBitmapFormat, PdfColor, PdfDocument, PdfPage, PdfPageRenderRotation,
    PdfRenderConfig, Pdfium, PdfiumError, PdfiumInternalError,
};

use crate::coords::PageBox;
use crate::text::{self, RawChar};

/// Most pages kept in the text cache.
const TEXT_CACHE_PAGES: usize = 256;

/// One open document for the lifetime of the process.
pub struct Session<'a> {
    pdfium: &'a Pdfium,
    document: Option<PdfDocument<'a>>,
    source: PathBuf,
    text_cache: HashMap<u32, Vec<TextChar>>,
}

impl std::fmt::Debug for Session<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Session")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

impl<'a> Session<'a> {
    /// A session without an open document.
    pub fn new(pdfium: &'a Pdfium) -> Self {
        Self {
            pdfium,
            document: None,
            source: PathBuf::new(),
            text_cache: HashMap::new(),
        }
    }

    /// Answers one request.
    pub fn handle(&mut self, request: PagedRequest) -> PagedResponse {
        let id = request.id();
        let result = match request {
            PagedRequest::Open { source, .. } => self
                .open(&source)
                .map(|pages| PagedResponse::Opened { id, pages }),
            PagedRequest::Render {
                page,
                rotation,
                scale,
                clip,
                output,
                ..
            } => self
                .render(page, rotation, scale, clip, &output)
                .map(|(width, height)| PagedResponse::Rendered { id, width, height }),
            PagedRequest::Text { page, .. } => self
                .text(page)
                .map(|chars| PagedResponse::Text { id, chars }),
            PagedRequest::Search {
                query,
                match_case,
                start_page,
                max_pages,
                ..
            } => self
                .search(&query, match_case, start_page, max_pages)
                .map(|(hits, next_page)| PagedResponse::Matches {
                    id,
                    hits,
                    next_page,
                }),
            PagedRequest::Save {
                output,
                pages,
                markup,
                ..
            } => crate::save::save(self.pdfium, &self.source, &output, &pages, &markup)
                .map(|()| PagedResponse::Saved { id }),
            PagedRequest::Close { .. } => Err("close has no response".into()),
        };
        result.unwrap_or_else(|message| PagedResponse::Error { id, message })
    }

    fn open(&mut self, source: &Path) -> Result<Vec<PageSize>, String> {
        let document = self
            .pdfium
            .load_pdf_from_file(source, None)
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
        self.document = Some(document);
        source.clone_into(&mut self.source);
        self.text_cache.clear();
        Ok(pages)
    }

    fn page(&self, index: u32) -> Result<PdfPage<'_>, String> {
        let document = self.document.as_ref().ok_or("No document is open")?;
        let index = i32::try_from(index).map_err(|_| "This page does not exist")?;
        document
            .pages()
            .get(index)
            .map_err(|_| "This page does not exist".into())
    }

    fn render(
        &self,
        index: u32,
        rotation: PageRotation,
        scale: f32,
        clip: Option<RenderClip>,
        output: &Path,
    ) -> Result<(u32, u32), String> {
        let page = self.page(index)?;
        let size = PageSize {
            width: page.width().value,
            height: page.height().value,
        };
        let (full_width, full_height) = render_output_size(size, rotation, scale);
        let clip = clip.unwrap_or(RenderClip {
            x: 0,
            y: 0,
            width: full_width,
            height: full_height,
        });
        if !clip.fits(full_width, full_height)
            || render_buffer_len(clip.width, clip.height).is_none()
        {
            return Err("The page is too large to render at this zoom".into());
        }
        let config = PdfRenderConfig::new()
            .set_fixed_size(to_i32(full_width)?, to_i32(full_height)?)
            .set_origin(-to_i32(clip.x)?, -to_i32(clip.y)?)
            .rotate(pdfium_rotation(rotation), false)
            .set_format(PdfBitmapFormat::BGRA)
            // `pdfium-render` turns on `FPDF_REVERSE_BYTE_ORDER` by default, which makes PDFium
            // write RGBA into the BGRA bitmap; the protocol wants the bytes as BGRA.
            .set_reverse_byte_order(false)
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
        let expected = render_buffer_len(clip.width, clip.height).unwrap_or(0);
        if u64::try_from(pixels.len()).ok() != Some(expected) {
            return Err("PDFium returned an unexpected bitmap".into());
        }
        let mut file = BufWriter::new(File::create(output).map_err(|error| error.to_string())?);
        file.write_all(&pixels)
            .and_then(|()| file.flush())
            .map_err(|error| error.to_string())?;
        Ok((clip.width, clip.height))
    }

    fn text(&mut self, index: u32) -> Result<Vec<TextChar>, String> {
        if let Some(chars) = self.text_cache.get(&index) {
            return Ok(chars.clone());
        }
        let chars = self.extract_text(index)?;
        if self.text_cache.len() >= TEXT_CACHE_PAGES {
            self.text_cache.clear();
        }
        self.text_cache.insert(index, chars.clone());
        Ok(chars)
    }

    fn extract_text(&self, index: u32) -> Result<Vec<TextChar>, String> {
        let page = self.page(index)?;
        let page_box = page_box(&page)?;
        let text = page
            .text()
            .map_err(|error| format!("Could not read the text: {error}"))?;
        let chars = text.chars();
        let raw = chars.iter().map(|entry| {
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
        });
        let raw = raw.collect::<Vec<_>>();
        Ok(text::assemble(raw))
    }

    fn search(
        &mut self,
        query: &str,
        match_case: bool,
        start_page: u32,
        max_pages: u32,
    ) -> Result<(Vec<SearchHit>, Option<u32>), String> {
        let count = self
            .document
            .as_ref()
            .and_then(|document| u32::try_from(document.pages().len()).ok())
            .ok_or("No document is open")?;
        let end = start_page.saturating_add(max_pages.max(1)).min(count);
        let mut hits = Vec::new();
        for page in start_page..end {
            let chars = self.text(page)?;
            hits.extend(text::find(&chars, page, query, match_case));
        }
        Ok((hits, (end < count).then_some(end)))
    }
}

/// The page's visible box (`CropBox` within `MediaBox`) and `/Rotate`.
pub(crate) fn page_box(page: &PdfPage<'_>) -> Result<PageBox, String> {
    let boundaries = page.boundaries();
    let media = boundaries
        .media()
        .map_err(|error| format!("Invalid page box: {error}"))?
        .bounds;
    let visible = boundaries.crop().map_or(media, |crop| crop.bounds);
    let rotate = match page.rotation().unwrap_or(PdfPageRenderRotation::None) {
        PdfPageRenderRotation::None => PageRotation::None,
        PdfPageRenderRotation::Degrees90 => PageRotation::Clockwise,
        PdfPageRenderRotation::Degrees180 => PageRotation::Half,
        PdfPageRenderRotation::Degrees270 => PageRotation::CounterClockwise,
    };
    Ok(PageBox {
        left: visible.left().value.max(media.left().value),
        bottom: visible.bottom().value.max(media.bottom().value),
        right: visible.right().value.min(media.right().value),
        top: visible.top().value.min(media.top().value),
        rotate,
    })
}

pub(crate) const fn pdfium_rotation(rotation: PageRotation) -> PdfPageRenderRotation {
    match rotation {
        PageRotation::None => PdfPageRenderRotation::None,
        PageRotation::Clockwise => PdfPageRenderRotation::Degrees90,
        PageRotation::Half => PdfPageRenderRotation::Degrees180,
        PageRotation::CounterClockwise => PdfPageRenderRotation::Degrees270,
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
