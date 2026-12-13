//! Raw byte editing for hex tabs: a piece table over a file that is read in pages, with undo,
//! redo, search, and an atomic save that writes untouched bytes exactly as they were.
//!
//! Nothing here loads the whole file. Unchanged bytes stay in the file and are read on demand
//! ([`FileSource`]); edits only add small byte chunks. The UI reads visible rows through a
//! [`PageCache`] and loads missing pages off the UI thread; search and save stream a
//! [`HexSnapshot`] on a background thread.

mod buffer;
mod cache;
mod cursor;
mod format;
mod pieces;
mod save;
mod search;
mod snapshot;
mod source;
#[cfg(test)]
mod tests;

use std::io;

pub use buffer::{Change, HexBuffer, Missing};
pub use cache::{PAGE_CACHE_PAGES, PageCache, PageKey};
pub use cursor::{HexCursor, Motion, moved};
pub use format::{
    BYTES_PER_ROW, HexPane, RowLayout, parse_hex_bytes, parse_offset, printable, row_count,
};
pub use save::{HexSaveTarget, HexSaved, save};
pub use search::{MAX_NEEDLE, SearchQuery, find};
pub use snapshot::HexSnapshot;
pub use source::{FileSource, PAGE_SIZE, Stamp};

use crate::CoreError;

/// Why a hex buffer could not be read or saved. Edits in memory are never lost by an error.
#[derive(Debug, thiserror::Error)]
pub enum HexError {
    /// Reading or writing failed.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// The file was replaced or changed by another program since it was opened; saving over it
    /// needs confirmation.
    #[error("The file changed on disk since it was opened")]
    Conflict,
    /// Another program rewrote the opened file in place, so its original bytes cannot be read
    /// anymore. The edits stay in memory; reload the file to continue.
    #[error(
        "Another program rewrote the file in place, so its original bytes are no longer available. Reload the file to continue"
    )]
    SourceChanged,
    /// Remote (SSH) files cannot be opened as hex.
    #[error("Files on SSH hosts cannot be opened as hex")]
    Remote,
    /// The save itself failed (read-only, locked, dangling symlink, …); nothing was written.
    #[error("{0}")]
    Save(CoreError),
}
