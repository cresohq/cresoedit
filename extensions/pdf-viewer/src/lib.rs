//! PDF Viewer extension: serves the paged-document protocol (`creso_extension_api::paged`)
//! with a statically linked PDFium.

mod coords;
mod document;
mod save;
#[cfg(test)]
mod tests;
mod text;

use std::io::{self, BufRead, Write};

use creso_extension_api::paged::{PagedRequest, PagedResponse};
use pdfium_render::prelude::Pdfium;

pub use document::Session;

/// Reads requests line by line, answers each one, and returns on `close` or end of input.
///
/// # Errors
/// Fails only when writing a response fails.
pub fn serve(input: impl BufRead, output: impl Write) -> io::Result<()> {
    let pdfium = Pdfium::bind_to_statically_linked_library().map(Pdfium::new);
    serve_with(pdfium.as_ref().ok(), input, output)
}

/// [`serve`] with an already bound PDFium (`None` answers every request with an error).
///
/// # Errors
/// Fails only when writing a response fails.
pub fn serve_with(
    pdfium: Option<&Pdfium>,
    input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    let mut session = pdfium.map(Session::new);
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<PagedRequest>(&line) {
            Ok(PagedRequest::Close { .. }) => return Ok(()),
            Ok(request) => match session.as_mut() {
                Some(session) => session.handle(request),
                None => PagedResponse::Error {
                    id: request.id(),
                    message: "PDFium could not be loaded".into(),
                },
            },
            Err(error) => PagedResponse::Error {
                id: 0,
                message: format!("Invalid request: {error}"),
            },
        };
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}
