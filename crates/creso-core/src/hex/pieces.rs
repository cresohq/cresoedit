//! The piece table: the buffer's bytes as a list of ranges into opened files and edit chunks.

use std::sync::Arc;

use super::source::FileSource;

/// Where a piece's bytes live.
#[derive(Debug, Clone)]
pub(crate) enum Chunk {
    /// Unchanged bytes of an opened file.
    File(Arc<FileSource>),
    /// Bytes typed or inserted by the user.
    Bytes(Arc<[u8]>),
}

/// A range of a chunk.
#[derive(Debug, Clone)]
pub(crate) struct Piece {
    pub(crate) chunk: Chunk,
    pub(crate) start: u64,
    pub(crate) len: u64,
}

impl Piece {
    pub(crate) fn file(source: Arc<FileSource>) -> Option<Self> {
        let len = source.len();
        (len > 0).then(|| Self {
            chunk: Chunk::File(source),
            start: 0,
            len,
        })
    }

    pub(crate) fn bytes(bytes: &[u8]) -> Option<Self> {
        (!bytes.is_empty()).then(|| Self {
            chunk: Chunk::Bytes(bytes.into()),
            start: 0,
            len: bytes.len() as u64,
        })
    }

    /// The part of this piece from `from` (relative) on, `len` bytes long.
    fn sub(&self, from: u64, len: u64) -> Self {
        Self {
            chunk: self.chunk.clone(),
            start: self.start + from,
            len,
        }
    }
}

/// Total length of `pieces`.
pub(crate) fn total_len(pieces: &[Piece]) -> u64 {
    pieces.iter().map(|piece| piece.len).sum()
}

/// The buffer's pieces in order, with their end offsets for lookups.
#[derive(Debug, Clone, Default)]
pub(crate) struct Pieces {
    list: Vec<Piece>,
    /// `ends[i]` is the buffer offset right after piece `i`.
    ends: Vec<u64>,
}

impl Pieces {
    pub(crate) fn new(pieces: Vec<Piece>) -> Self {
        let mut table = Self {
            list: pieces.into_iter().filter(|piece| piece.len > 0).collect(),
            ends: Vec::new(),
        };
        table.reindex();
        table
    }

    pub(crate) fn len(&self) -> u64 {
        self.ends.last().copied().unwrap_or(0)
    }

    pub(crate) const fn count(&self) -> usize {
        self.list.len()
    }

    fn reindex(&mut self) {
        self.ends.clear();
        let mut end = 0;
        for piece in &self.list {
            end += piece.len;
            self.ends.push(end);
        }
    }

    /// Index of the piece containing `offset` and where that piece starts, or `None` at or
    /// past the end.
    fn locate(&self, offset: u64) -> Option<(usize, u64)> {
        let index = self.ends.partition_point(|end| *end <= offset);
        let piece = self.list.get(index)?;
        let end = self.ends.get(index)?;
        Some((index, end - piece.len))
    }

    /// Makes `offset` a piece boundary and returns the index of the first piece at or after it.
    fn split(&mut self, offset: u64) -> usize {
        let Some((index, start)) = self.locate(offset) else {
            return self.list.len();
        };
        if start == offset {
            return index;
        }
        let Some(piece) = self.list.get(index).cloned() else {
            return self.list.len();
        };
        let head = offset - start;
        let left = piece.sub(0, head);
        let right = piece.sub(head, piece.len - head);
        self.list.splice(index..=index, [left, right]);
        index + 1
    }

    /// Replaces `remove` bytes at `offset` with `insert` and returns the removed pieces. The
    /// range is clamped to the buffer.
    pub(crate) fn replace(&mut self, offset: u64, remove: u64, insert: Vec<Piece>) -> Vec<Piece> {
        let offset = offset.min(self.len());
        let end = offset.saturating_add(remove).min(self.len());
        let first = self.split(offset);
        self.reindex();
        let last = self.split(end);
        let removed: Vec<Piece> = self
            .list
            .splice(
                first..last,
                insert.into_iter().filter(|piece| piece.len > 0),
            )
            .collect();
        self.reindex();
        removed
    }

    /// The pieces covering `len` bytes at `offset` (clamped to the buffer), cut to that range.
    pub(crate) fn range(&self, offset: u64, len: u64) -> Vec<Piece> {
        let end = offset.saturating_add(len).min(self.len());
        let mut out = Vec::new();
        let Some((mut index, mut start)) = self.locate(offset) else {
            return out;
        };
        let mut position = offset;
        while position < end {
            let Some(piece) = self.list.get(index) else {
                break;
            };
            let from = position - start;
            let take = (piece.len - from).min(end - position);
            out.push(piece.sub(from, take));
            position += take;
            start += piece.len;
            index += 1;
        }
        out
    }

    /// Calls `read` for each piece part covering `len` bytes at `offset`, in order.
    pub(crate) fn for_each_in<E>(
        &self,
        offset: u64,
        len: u64,
        mut read: impl FnMut(&Piece) -> Result<(), E>,
    ) -> Result<(), E> {
        for piece in self.range(offset, len) {
            read(&piece)?;
        }
        Ok(())
    }
}
