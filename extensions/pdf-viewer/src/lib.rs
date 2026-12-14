//! PDF Viewer extension: a canvas editor (`surface = "canvas"`) for `.pdf` files.
//!
//! - CresoEdit scrolls, zooms and caches tiles; the extension renders the tiles it is asked for
//!   with PDFium (`crate::pdfium`) and draws unsaved highlights into them.
//! - Text selection, search matches and the picked highlight or pages are overlays the host
//!   draws, so dragging never waits for a tile.
//! - Pages can be rotated, moved and deleted, text highlighted, all with undo; Save writes a
//!   new PDF from the copy taken when the file opened, and recovery replays the edits.
//!
//! On platforms without a pinned PDFium build the crate still compiles, but every open fails
//! with a message.

pub mod editor;
pub mod edits;
pub mod model;
pub mod pdf;
#[cfg(pdfium)]
pub mod pdfium;
pub mod search;
pub mod selection;
pub mod service;

/// The engine for this process: PDFium, or one that explains why it is missing.
pub fn engine() -> Box<dyn pdf::Engine> {
    #[cfg(pdfium)]
    {
        match pdfium::engine() {
            Ok(engine) => Box::new(engine),
            Err(message) => {
                use std::io::Write as _;
                // The host copies stderr into the extension's log.
                writeln!(std::io::stderr().lock(), "{message}").ok();
                Box::new(pdf::Unavailable(message))
            }
        }
    }
    #[cfg(not(pdfium))]
    {
        Box::new(pdf::Unavailable(
            "The PDF Viewer is not available on this platform yet".into(),
        ))
    }
}
