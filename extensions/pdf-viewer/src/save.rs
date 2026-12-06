//! `save`: page order, added rotations, and Highlight annotations, written as a full document.

use std::path::Path;

use creso_extension_api::paged::{Markup, PageRotation, SavePage};
use pdfium_render::prelude::{
    PdfColor, PdfDocument, PdfPage, PdfPageAnnotationCommon, PdfPageRenderRotation, PdfPoints,
    PdfQuadPoints, PdfRect, Pdfium,
};

use crate::document::{page_box, pdfium_rotation};

/// Writes `source` with `pages` in order and `markup` added to `output`.
pub(crate) fn save(
    pdfium: &Pdfium,
    source: &Path,
    output: &Path,
    pages: &[SavePage],
    markup: &[Markup],
) -> Result<(), String> {
    let load = || {
        pdfium
            .load_pdf_from_file(source, None)
            .map_err(|error| format!("Could not open the PDF: {error}"))
    };
    let mut document = load()?;
    let count = u32::try_from(document.pages().len()).map_err(|_| "Invalid page count")?;
    let in_order = pages
        .windows(2)
        .all(|pair| matches!(pair, [a, b] if a.source < b.source));
    if in_order {
        // Edit in place so forms, outlines, and metadata survive.
        edit_pages(&document, pages, markup)?;
        for index in (0..count).rev() {
            if !pages.iter().any(|page| page.source == index) {
                page_at(&document, index)?
                    .delete()
                    .map_err(|error| format!("Could not delete a page: {error}"))?;
            }
        }
    } else {
        // Reordering: edit a second copy, append its pages in the new order, drop the originals.
        let edited = load()?;
        edit_pages(&edited, pages, markup)?;
        for (offset, page) in pages.iter().enumerate() {
            let source = i32::try_from(page.source).map_err(|_| "Invalid page")?;
            let destination =
                i32::try_from(count as usize + offset).map_err(|_| "Too many pages")?;
            document
                .pages_mut()
                .copy_page_from_document(&edited, source, destination)
                .map_err(|error| format!("Could not reorder the pages: {error}"))?;
        }
        for _ in 0..count {
            page_at(&document, 0)?
                .delete()
                .map_err(|error| format!("Could not reorder the pages: {error}"))?;
        }
    }
    document
        .save_to_file(output)
        .map_err(|error| format!("Could not write the PDF: {error}"))
}

fn page_at<'a>(document: &'a PdfDocument<'_>, index: u32) -> Result<PdfPage<'a>, String> {
    let index = i32::try_from(index).map_err(|_| "Invalid page")?;
    document
        .pages()
        .get(index)
        .map_err(|_| "This page does not exist".into())
}

/// Adds rotations and highlights to the listed source pages.
fn edit_pages(
    document: &PdfDocument<'_>,
    pages: &[SavePage],
    markup: &[Markup],
) -> Result<(), String> {
    for page in pages {
        let mut target = page_at(document, page.source)?;
        for mark in markup.iter().filter(|mark| mark.page() == page.source) {
            add_markup(&mut target, mark)?;
        }
        if page.rotation != PageRotation::None {
            let current = match target.rotation().unwrap_or(PdfPageRenderRotation::None) {
                PdfPageRenderRotation::None => PageRotation::None,
                PdfPageRenderRotation::Degrees90 => PageRotation::Clockwise,
                PdfPageRenderRotation::Degrees180 => PageRotation::Half,
                PdfPageRenderRotation::Degrees270 => PageRotation::CounterClockwise,
            };
            let mut total = current;
            for _ in 0..page.rotation.degrees() / 90 {
                total = total.rotate_right();
            }
            target.set_rotation(pdfium_rotation(total));
        }
    }
    Ok(())
}

fn add_markup(page: &mut PdfPage<'_>, mark: &Markup) -> Result<(), String> {
    let Markup::Highlight { quads, color, .. } = mark;
    let page_box = page_box(page)?;
    let [red, green, blue] = color.0;
    let mut bounds: Option<[f32; 4]> = None;
    let corners: Vec<[(f32, f32); 4]> = quads
        .iter()
        .map(|quad| page_box.quad_to_user(*quad))
        .collect();
    for corner in corners.iter().flatten() {
        let (x, y) = *corner;
        bounds = Some(bounds.map_or([x, y, x, y], |[left, bottom, right, top]| {
            [left.min(x), bottom.min(y), right.max(x), top.max(y)]
        }));
    }
    let [left, bottom, right, top] = bounds.ok_or("A highlight needs at least one box")?;
    let failed =
        |error: pdfium_render::prelude::PdfiumError| format!("Could not add a highlight: {error}");
    let mut annotation = page
        .annotations_mut()
        .create_highlight_annotation()
        .map_err(failed)?;
    for [ul, ur, ll, lr] in corners {
        annotation
            .attachment_points_mut()
            .create_attachment_point_at_end(PdfQuadPoints::new_from_values(
                ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1,
            ))
            .map_err(failed)?;
    }
    annotation
        .set_bounds(PdfRect::new(
            PdfPoints::new(bottom),
            PdfPoints::new(left),
            PdfPoints::new(top),
            PdfPoints::new(right),
        ))
        .map_err(failed)?;
    annotation
        .set_stroke_color(PdfColor::new(red, green, blue, 255))
        .map_err(failed)?;
    Ok(())
}
