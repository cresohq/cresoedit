//! Raw byte editing for hex tabs: a piece table over a file that is read in pages, with undo,
//! redo, search, and an atomic save that writes untouched bytes exactly as they were.
//!
//! Nothing here loads the whole file. Unchanged bytes stay in the file and are read on demand
//! ([`FileSource`]); edits only add small byte chunks. Visible rows, search, and save read
//! through a [`HexSnapshot`].

mod buffer;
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

pub(crate) use buffer::{Change, HexBuffer};
pub(crate) use cursor::{HexCursor, Motion, moved};
pub(crate) use format::{
    BYTES_PER_ROW, HexPane, offset_digits, parse_hex_bytes, parse_offset, printable, row_count,
};
pub(crate) use save::{HexSaveTarget, save};
pub(crate) use search::{MAX_NEEDLE, SearchQuery, find};
pub(crate) use snapshot::HexSnapshot;
pub(crate) use source::{FileSource, Stamp};

use creso_extension_api::files::SaveError;

/// Why a hex buffer could not be read or saved. Edits in memory are never lost by an error.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HexError {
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
    Save(SaveError),
}
