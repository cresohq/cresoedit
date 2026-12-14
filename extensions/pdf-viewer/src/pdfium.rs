//! The PDF library: PDFium, linked statically on macOS and embedded in the executable on Linux
//! (see `build.rs`).

mod binding;
mod coords;
mod document;
mod save;
#[cfg(test)]
mod tests;
mod text;

pub use document::PdfiumEngine;

/// Binds PDFium for the rest of the process.
///
/// # Errors
/// Why PDFium could not be loaded, as shown to the user.
pub fn engine() -> Result<PdfiumEngine, String> {
    let pdfium = binding::bind().map_err(|error| unavailable_message(&error.to_string()))?;
    // One binding serves every document until the process exits.
    Ok(PdfiumEngine::new(Box::leak(Box::new(pdfium))))
}

/// The error every open gets when PDFium could not be bound, with the reason it failed.
pub fn unavailable_message(reason: &str) -> String {
    format!("PDFium could not be loaded: {reason}")
}
