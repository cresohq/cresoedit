//! The editable bytes of a hex tab: overwrite, insert, delete, undo, redo, and dirty state.

use std::path::Path;
use std::sync::Arc;

use super::pieces::{Chunk, Piece, Pieces, total_len};
use super::source::FileSource;
use super::{HexError, HexSnapshot};

/// What an edit, undo, or redo changed: `len` bytes now stand at `offset` (where the cursor
/// goes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Change {
    /// First changed byte.
    pub(crate) offset: u64,
    /// Bytes that now stand there (0 after a deletion).
    pub(crate) len: u64,
}

/// One undoable step.
#[derive(Debug, Clone)]
struct Edit {
    /// Identifies the buffer state after this edit (dirty tracking).
    id: u64,
    offset: u64,
    removed: Vec<Piece>,
    inserted: Vec<Piece>,
}

/// The bytes of one hex tab.
#[derive(Debug, Clone)]
pub(crate) struct HexBuffer {
    /// Shared with snapshots; cloned on the next edit while one is alive.
    pieces: Arc<Pieces>,
    /// The file the tab shows (the last saved or opened version).
    source: Arc<FileSource>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    next_id: u64,
    /// State id when the buffer last matched the file; `None` once that state is unreachable.
    saved: Option<u64>,
    revision: u64,
}

impl HexBuffer {
    /// Opens `path`. Reads only its metadata; pages load on demand.
    ///
    /// # Errors
    /// As [`FileSource::open`].
    pub(crate) fn open(path: &Path) -> Result<Self, HexError> {
        Ok(Self::from_source(FileSource::open(path)?))
    }

    /// A buffer showing `source` unchanged.
    pub(crate) fn from_source(source: Arc<FileSource>) -> Self {
        Self {
            pieces: Arc::new(Pieces::new(
                Piece::file(source.clone()).into_iter().collect(),
            )),
            source,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            saved: Some(0),
            revision: 0,
        }
    }

    /// Current length in bytes.
    pub(crate) fn len(&self) -> u64 {
        self.pieces.len()
    }

    /// The opened (or last saved) file.
    pub(crate) const fn source(&self) -> &Arc<FileSource> {
        &self.source
    }

    /// Bumped by every change (edit, undo, redo, save); a cheap redraw key.
    pub(crate) const fn revision(&self) -> u64 {
        self.revision
    }

    fn state(&self) -> u64 {
        self.undo.last().map_or(0, |edit| edit.id)
    }

    /// Whether the bytes differ from the file's last saved state.
    pub(crate) fn is_dirty(&self) -> bool {
        self.saved != Some(self.state())
    }

    /// Reconstruct a save boundary in an in-memory edit history. In particular,
    /// the next hex digit must not merge into the saved edit.
    pub(crate) fn note_save_boundary(&mut self) {
        self.saved = Some(self.state());
    }

    /// Whether there is an edit to undo.
    #[cfg(test)]
    pub(crate) const fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// A read-only view of the current bytes for a background search or save.
    pub(crate) fn snapshot(&self) -> HexSnapshot {
        HexSnapshot {
            pieces: self.pieces.clone(),
        }
    }

    fn apply(&mut self, offset: u64, remove: u64, inserted: Vec<Piece>) -> Option<Change> {
        let offset = offset.min(self.len());
        let len = total_len(&inserted);
        let removed = Arc::make_mut(&mut self.pieces).replace(offset, remove, inserted.clone());
        if removed.is_empty() && inserted.is_empty() {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.undo.push(Edit {
            id,
            offset,
            removed,
            inserted,
        });
        self.redo.clear();
        self.revision += 1;
        Some(Change { offset, len })
    }

    /// Writes `bytes` over the bytes at `offset`; bytes past the end are appended.
    pub(crate) fn overwrite(&mut self, offset: u64, bytes: &[u8]) -> Option<Change> {
        let remove = (bytes.len() as u64).min(self.len().saturating_sub(offset));
        self.apply(offset, remove, Piece::bytes(bytes).into_iter().collect())
    }

    /// Inserts `bytes` before the byte at `offset`.
    pub(crate) fn insert(&mut self, offset: u64, bytes: &[u8]) -> Option<Change> {
        self.apply(offset, 0, Piece::bytes(bytes).into_iter().collect())
    }

    /// Deletes `len` bytes at `offset`.
    pub(crate) fn delete(&mut self, offset: u64, len: u64) -> Option<Change> {
        self.apply(offset, len, Vec::new())
    }

    /// Sets the byte at `offset` to `byte` as part of the last edit when that edit wrote
    /// exactly this one byte (the second hex digit of a byte). Otherwise a new overwrite.
    pub(crate) fn amend_byte(&mut self, offset: u64, byte: u8) -> Option<Change> {
        let mergeable = self.undo.last().is_some_and(|edit| {
            edit.offset == offset && total_len(&edit.inserted) == 1 && self.saved != Some(edit.id)
        });
        if !mergeable || offset >= self.len() {
            return self.overwrite(offset, &[byte]);
        }
        let Some(previous) = self.undo.pop() else {
            return self.overwrite(offset, &[byte]);
        };
        let inserted: Vec<Piece> = Piece::bytes(&[byte]).into_iter().collect();
        Arc::make_mut(&mut self.pieces).replace(offset, 1, inserted.clone());
        let id = self.next_id;
        self.next_id += 1;
        self.undo.push(Edit {
            id,
            offset,
            removed: previous.removed,
            inserted,
        });
        self.redo.clear();
        self.revision += 1;
        Some(Change { offset, len: 1 })
    }

    /// Reverts the last edit.
    pub(crate) fn undo(&mut self) -> Option<Change> {
        let edit = self.undo.pop()?;
        let len = total_len(&edit.removed);
        Arc::make_mut(&mut self.pieces).replace(
            edit.offset,
            total_len(&edit.inserted),
            edit.removed.clone(),
        );
        let offset = edit.offset;
        self.redo.push(edit);
        self.revision += 1;
        Some(Change { offset, len })
    }

    /// Applies the last undone edit again.
    pub(crate) fn redo(&mut self) -> Option<Change> {
        let edit = self.redo.pop()?;
        let len = total_len(&edit.inserted);
        Arc::make_mut(&mut self.pieces).replace(
            edit.offset,
            total_len(&edit.removed),
            edit.inserted.clone(),
        );
        let offset = edit.offset;
        self.undo.push(edit);
        self.revision += 1;
        Some(Change { offset, len })
    }

    /// Adopts the file a save just wrote: the buffer now reads from it and is clean. Undo
    /// history is kept while the bytes it restores are still readable (the old file was
    /// replaced, not rewritten in place).
    ///
    /// Returns `false` (and changes nothing) when `saved` does not hold the buffer's bytes.
    pub(crate) fn mark_saved(&mut self, saved: Arc<FileSource>) -> bool {
        if saved.len() != self.len() {
            return false;
        }
        let history_readable = self.history_readable(&saved);
        self.pieces = Arc::new(Pieces::new(
            Piece::file(saved.clone()).into_iter().collect(),
        ));
        self.source = saved;
        if !history_readable {
            self.undo.clear();
            self.redo.clear();
        }
        self.note_save_boundary();
        self.revision += 1;
        true
    }

    /// Whether every file the undo history reads from still has its opened content.
    fn history_readable(&self, saved: &Arc<FileSource>) -> bool {
        self.undo
            .iter()
            .chain(&self.redo)
            .flat_map(|edit| edit.removed.iter().chain(&edit.inserted))
            .filter_map(|piece| match &piece.chunk {
                Chunk::File(source) if !Arc::ptr_eq(source, saved) => Some(source),
                _ => None,
            })
            .all(|source| source.is_intact().unwrap_or(false))
    }
}
