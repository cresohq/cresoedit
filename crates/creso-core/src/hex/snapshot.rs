//! A read-only copy of a buffer's piece list for background work (search, save).

use std::io::Write;
use std::sync::Arc;

use super::HexError;
use super::pieces::{Chunk, Pieces};

/// Bytes read or written per step while streaming.
const STREAM_CHUNK: u64 = 256 * 1024;

/// The bytes of a buffer at one moment. Cheap to take; reads go to the files directly.
#[derive(Debug, Clone)]
pub struct HexSnapshot {
    pub(crate) pieces: Arc<Pieces>,
}

impl HexSnapshot {
    /// Length in bytes.
    pub fn len(&self) -> u64 {
        self.pieces.len()
    }

    /// Whether the snapshot holds no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Fills `buf` with the bytes at `offset`. Blocking.
    ///
    /// # Errors
    /// Fails for a range past the end, a file rewritten in place, or I/O errors.
    pub fn read(&self, offset: u64, buf: &mut [u8]) -> Result<(), HexError> {
        let len = buf.len() as u64;
        if offset.checked_add(len).is_none_or(|end| end > self.len()) {
            return Err(HexError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "read past the end of the buffer",
            )));
        }
        let mut filled = 0_usize;
        self.pieces.for_each_in(offset, len, |piece| {
            let count = usize::try_from(piece.len).unwrap_or(usize::MAX);
            let Some(target) = buf.get_mut(filled..filled.saturating_add(count)) else {
                return Err(HexError::Io(std::io::Error::other("buffer range")));
            };
            match &piece.chunk {
                Chunk::File(source) => source.read_at(piece.start, target)?,
                Chunk::Bytes(bytes) => {
                    let start = usize::try_from(piece.start).unwrap_or(usize::MAX);
                    let part = bytes
                        .get(start..start.saturating_add(count))
                        .ok_or_else(|| HexError::Io(std::io::Error::other("edit range")))?;
                    target.copy_from_slice(part);
                }
            }
            filled += count;
            Ok(())
        })
    }

    /// Writes every byte to `writer` in order. Blocking.
    ///
    /// # Errors
    /// As [`Self::read`], plus write errors.
    pub fn write_to(&self, writer: &mut impl Write) -> Result<(), HexError> {
        let len = self.len();
        let mut buf = vec![0; usize::try_from(STREAM_CHUNK.min(len)).unwrap_or(0)];
        let mut offset = 0;
        while offset < len {
            let take = usize::try_from((len - offset).min(STREAM_CHUNK)).unwrap_or(0);
            let Some(part) = buf.get_mut(..take) else {
                break;
            };
            self.read(offset, part)?;
            writer.write_all(part)?;
            offset += take as u64;
        }
        Ok(())
    }
}
