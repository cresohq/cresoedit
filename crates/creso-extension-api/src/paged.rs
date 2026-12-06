//! Version 1 protocol for paged documents (PDF) served by one long-lived process per document.
//!
//! The host writes one JSON request per line to the extension's stdin and waits for the
//! response line with the same `id` before it sends the next request. Pixels never travel
//! through the pipe: renders go to a file owned by the host. Page sizes and text boxes use
//! points of the page's `CropBox` in its displayed orientation (after the page's own `/Rotate`),
//! with the origin at the displayed top-left corner and y pointing down.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod geometry;
mod markup;
#[cfg(test)]
mod tests;

pub use geometry::{PageRotation, PageSize, RenderClip, render_buffer_len, render_output_size};
pub use markup::{MAX_HIGHLIGHT_QUADS, MAX_MARKUP, Markup, MarkupColor};

/// Version required in a paged-document extension manifest.
pub const VERSION: u32 = 1;
/// Largest render side in pixels; bigger pages are requested as tiles through `clip`.
pub const MAX_RENDER_SIDE: u32 = 8192;
/// Largest render output in bytes (BGRA8).
pub const MAX_RENDER_BYTES: u64 = 64 * 1024 * 1024;
/// Largest response line the host accepts.
pub const MAX_RESPONSE_LINE: usize = 16 * 1024 * 1024;
/// Pages the host asks for in one `search` request.
pub const SEARCH_CHUNK_PAGES: u32 = 16;
/// Longest search query in Unicode scalars.
pub const MAX_QUERY_CHARS: usize = 512;

/// Paged formats a `paged-document` extension can claim in `document_formats`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentFormat {
    /// Portable Document Format.
    Pdf,
}

impl DocumentFormat {
    /// Determines the format advertised by a file name.
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        extension.eq_ignore_ascii_case("pdf").then_some(Self::Pdf)
    }

    /// Canonical file extension.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
        }
    }

    /// Label shown to users.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
        }
    }
}

/// One character of a page's text layer.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct TextChar {
    /// The Unicode scalar.
    pub c: char,
    /// Box as `[x0, y0, x1, y1]` in points, or `None` for generated separators.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<[f32; 4]>,
}

/// A search match on one page, indexing that page's `text` characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct SearchHit {
    /// Zero-based page of the opened document.
    pub page: u32,
    /// Index of the first matching entry in the page's `chars`.
    pub start: u32,
    /// Number of matching entries.
    pub len: u32,
}

/// One page of the saved document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct SavePage {
    /// Zero-based page of the opened snapshot.
    pub source: u32,
    /// Rotation added by the user on top of the page's own `/Rotate`.
    pub rotation: PageRotation,
}

/// Request from the host. Every request carries an `id` that the response repeats.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PagedRequest {
    /// Open the read-only snapshot at `source`.
    Open {
        /// Request id.
        id: u64,
        /// Snapshot path owned by the host.
        source: PathBuf,
    },
    /// Render one page (or a tile of it) as opaque BGRA8 on white into `output`.
    Render {
        /// Request id.
        id: u64,
        /// Zero-based page.
        page: u32,
        /// Rotation added by the user.
        rotation: PageRotation,
        /// Output pixels per point.
        scale: f32,
        /// Tile of the full rotated output, in output pixels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<RenderClip>,
        /// File the extension writes; owned by the host.
        output: PathBuf,
    },
    /// Return the page's text layer.
    Text {
        /// Request id.
        id: u64,
        /// Zero-based page.
        page: u32,
    },
    /// Search up to `max_pages` pages starting at `start_page`.
    Search {
        /// Request id.
        id: u64,
        /// Text to find.
        query: String,
        /// Whether case must match.
        match_case: bool,
        /// First page to search.
        start_page: u32,
        /// Number of pages to search in this chunk.
        max_pages: u32,
    },
    /// Write the edited document to `output`.
    Save {
        /// Request id.
        id: u64,
        /// Temporary file next to the destination; owned by the host.
        output: PathBuf,
        /// Final page order; pages not listed are deleted.
        pages: Vec<SavePage>,
        /// Annotations to add.
        markup: Vec<Markup>,
    },
    /// Ask the process to exit. No response follows.
    Close {
        /// Request id.
        id: u64,
    },
}

impl PagedRequest {
    /// The request id.
    pub const fn id(&self) -> u64 {
        match self {
            Self::Open { id, .. }
            | Self::Render { id, .. }
            | Self::Text { id, .. }
            | Self::Search { id, .. }
            | Self::Save { id, .. }
            | Self::Close { id } => *id,
        }
    }
}

/// Response from the extension.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PagedResponse {
    /// The document is open.
    Opened {
        /// Request id.
        id: u64,
        /// Size of every page in points, in displayed orientation.
        pages: Vec<PageSize>,
    },
    /// The render file is written.
    Rendered {
        /// Request id.
        id: u64,
        /// Output width in pixels.
        width: u32,
        /// Output height in pixels.
        height: u32,
    },
    /// The page's text layer.
    Text {
        /// Request id.
        id: u64,
        /// One entry per Unicode scalar in text-layer order.
        chars: Vec<TextChar>,
    },
    /// Search results of one chunk.
    Matches {
        /// Request id.
        id: u64,
        /// Matches in page and text order.
        hits: Vec<SearchHit>,
        /// First page of the next chunk, or `None` at the end.
        next_page: Option<u32>,
    },
    /// The output file is written.
    Saved {
        /// Request id.
        id: u64,
    },
    /// A user-facing error.
    Error {
        /// Request id.
        id: u64,
        /// Description of the failure.
        message: String,
    },
}

impl PagedResponse {
    /// The id of the request this answers.
    pub const fn id(&self) -> u64 {
        match self {
            Self::Opened { id, .. }
            | Self::Rendered { id, .. }
            | Self::Text { id, .. }
            | Self::Matches { id, .. }
            | Self::Saved { id }
            | Self::Error { id, .. } => *id,
        }
    }
}

/// Why a save page list was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageListError {
    /// The list is empty; a document needs at least one page.
    Empty,
    /// A source page is outside the opened document.
    OutOfRange(u32),
    /// A source page is listed twice.
    Duplicate(u32),
}

/// Checks a save page list against the opened document's page count.
///
/// # Errors
/// Returns the first problem found.
pub fn validate_page_list(pages: &[SavePage], page_count: u32) -> Result<(), PageListError> {
    if pages.is_empty() {
        return Err(PageListError::Empty);
    }
    let mut seen = vec![false; usize::try_from(page_count).unwrap_or(0)];
    for page in pages {
        let slot = usize::try_from(page.source)
            .ok()
            .and_then(|index| seen.get_mut(index))
            .ok_or(PageListError::OutOfRange(page.source))?;
        if std::mem::replace(slot, true) {
            return Err(PageListError::Duplicate(page.source));
        }
    }
    Ok(())
}

/// Checks a search response chunk: hits on searched pages only, in order, and progress.
pub fn valid_matches(
    hits: &[SearchHit],
    next_page: Option<u32>,
    start_page: u32,
    max_pages: u32,
    page_count: u32,
) -> bool {
    let end = start_page.saturating_add(max_pages).min(page_count);
    let ordered = hits
        .windows(2)
        .all(|pair| matches!(pair, [a, b] if (a.page, a.start) <= (b.page, b.start)));
    ordered
        && hits
            .iter()
            .all(|hit| (start_page..end).contains(&hit.page) && hit.len > 0)
        && next_page.is_none_or(|next| next > start_page && next < page_count && next <= end)
}
