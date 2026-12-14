//! What the editor needs from a PDF library: page sizes, renders, the text layer, and saving.
//! PDFium implements it (`crate::pdfium`); the unit tests use a fake.

use std::path::Path;

use crate::model::{Markup, PageSize, Rotation, SavePage, TextChar};

/// Pixels of one tile: `[x, y, width, height]` of a full render that is `full` pixels large.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clip {
    /// Size of the whole rotated page at this scale.
    pub full: (u32, u32),
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// One open document. Implementations read from a private copy of the file, so the file itself
/// can be replaced by a save.
pub trait Pdf {
    /// Size of every page in points, in displayed orientation.
    fn pages(&self) -> &[PageSize];

    /// The text layer of a page.
    ///
    /// # Errors
    /// A user-facing message.
    fn text(&self, page: u32) -> Result<Vec<TextChar>, String>;

    /// Renders `clip` of page `page` turned by `rotation`: opaque RGBA on white, row by row.
    ///
    /// # Errors
    /// A user-facing message.
    fn render(&self, page: u32, rotation: Rotation, clip: Clip) -> Result<Vec<u8>, String>;

    /// Writes the document with `pages` in order and `markup` added to `output`.
    ///
    /// # Errors
    /// A user-facing message.
    fn save(&self, output: &Path, pages: &[SavePage], markup: &[Markup]) -> Result<(), String>;
}

/// Opens documents.
pub trait Engine {
    /// Opens the file at `path`.
    ///
    /// # Errors
    /// A user-facing message, for example for a damaged or password-protected file.
    fn open(&self, path: &Path) -> Result<Box<dyn Pdf>, String>;
}

/// An engine that cannot open anything, with the reason (PDFium missing or not loadable).
#[derive(Debug, Clone)]
pub struct Unavailable(pub String);

impl Engine for Unavailable {
    fn open(&self, _path: &Path) -> Result<Box<dyn Pdf>, String> {
        Err(self.0.clone())
    }
}
