//! Structurally shared text snapshots and atomic, streaming file persistence.

use std::io::Write;
use std::path::Path;

use ropey::Rope;

use super::LineEnding;
use super::atomic::{ReadOnlyPolicy, atomic_write_with_policy};
use crate::CoreError;
use crate::encoding::{TextEncoder, TextEncoding, UnrepresentableChar};

/// Cheap, `Send`-safe O(1) structurally shared snapshot of a [`super::Document`]'s rope buffer.
///
/// Allows capturing open tab contents on the UI thread without copying strings, then materializing
/// or streaming them on a background executor thread (identifier completion scanning, saving).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentTextSnapshot {
    pub(super) rope: Rope,
    /// The empty stand-in rope of a document a viewer shows without text (raster image, video):
    /// never file contents, so [`Self::save_to`] refuses to write it.
    pub(super) placeholder: bool,
}

impl DocumentTextSnapshot {
    /// Builds a snapshot from `\n`-normalized text.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn from_normalized(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
            placeholder: false,
        }
    }

    /// Materializes the snapshot into a contiguous UTF-8 string (intended for background threads).
    #[must_use]
    pub fn into_string(self) -> String {
        self.rope.to_string()
    }

    /// Returns the normalized byte length of the snapshot.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rope.len()
    }

    /// Returns `true` when the snapshot holds no text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rope.len() == 0
    }

    /// Returns the number of `\n` line feeds in the snapshot in O(1).
    #[must_use]
    pub fn line_feed_count(&self) -> usize {
        self.rope.len_lines(ropey::LineType::LF).saturating_sub(1)
    }

    /// Returns a stable 64-bit FNV-1a hash of the text, the same in every build and on every
    /// platform. O(n): call it on a background thread.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        self.rope.chunks().fold(FNV_OFFSET_BASIS, |hash, chunk| {
            fnv1a(hash, chunk.as_bytes())
        })
    }

    /// Returns the on-disk byte length after encoding with `line_ending` and `encoding`
    /// (including the byte order mark). O(1) except for UTF-16, which counts the characters
    /// outside the Basic Multilingual Plane.
    #[must_use]
    pub fn encoded_len(&self, line_ending: LineEnding, encoding: TextEncoding) -> usize {
        let added_crs = match line_ending {
            LineEnding::Lf => 0,
            LineEnding::Crlf => self.line_feed_count(),
        };
        let body = if encoding.is_utf8() {
            self.len().saturating_add(added_crs)
        } else {
            let units = self.rope.len_chars().saturating_add(added_crs);
            if encoding.is_single_byte() {
                units
            } else {
                // A four-byte UTF-8 sequence (lead byte 0xF0..) is a surrogate pair in UTF-16.
                let astral = self
                    .rope
                    .chunks()
                    .map(|chunk| chunk.bytes().filter(|byte| *byte >= 0xF0).count())
                    .sum::<usize>();
                units.saturating_add(astral).saturating_mul(2)
            }
        };
        body.saturating_add(encoding.bom().len())
    }

    /// Streams the snapshot chunk by chunk into `writer`, encoding line endings and characters on
    /// the fly so a large document is never materialized as one contiguous string.
    ///
    /// # Errors
    ///
    /// Returns any error reported by `writer`, or an [`std::io::ErrorKind::InvalidData`] error
    /// carrying an [`UnrepresentableChar`] when `encoding` cannot represent a character.
    pub fn write_encoded(
        &self,
        line_ending: LineEnding,
        encoding: TextEncoding,
        writer: &mut impl Write,
    ) -> std::io::Result<()> {
        writer.write_all(encoding.bom())?;
        if encoding.is_utf8() {
            for chunk in self.rope.chunks() {
                match line_ending {
                    LineEnding::Lf => writer.write_all(chunk.as_bytes())?,
                    LineEnding::Crlf => write_crlf_chunk(chunk, writer)?,
                }
            }
            return Ok(());
        }
        let mut encoder = TextEncoder::new(encoding);
        let mut buffer = Vec::new();
        for chunk in self.rope.chunks() {
            match line_ending {
                LineEnding::Lf => encoder.write(chunk, &mut buffer, writer)?,
                LineEnding::Crlf => {
                    let mut lines = chunk.split('\n');
                    if let Some(first) = lines.next() {
                        encoder.write(first, &mut buffer, writer)?;
                    }
                    for line in lines {
                        encoder.write("\r\n", &mut buffer, writer)?;
                        encoder.write(line, &mut buffer, writer)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Atomically writes the encoded snapshot to `path` (see [`super::atomic_write_with_policy`]).
    /// Nothing is written when `encoding` cannot represent a character.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Unrepresentable`] naming the first character `encoding` cannot
    /// represent, [`CoreError::ReadOnly`] if the file is not writable and `read_only` refuses
    /// it, [`CoreError::DanglingSymlink`] if `path` is a symlink to a missing file, or
    /// [`CoreError::Io`] if writing the temporary file, syncing, or renaming fails, or (with
    /// kind [`std::io::ErrorKind::InvalidInput`], nothing written) if the snapshot is the
    /// placeholder of a document without text, such as a raster image.
    pub fn save_to(
        &self,
        path: &Path,
        line_ending: LineEnding,
        encoding: TextEncoding,
        read_only: ReadOnlyPolicy,
    ) -> Result<(), CoreError> {
        if self.placeholder {
            return Err(CoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "this file has no text to save; it would be replaced with an empty file",
            )));
        }
        if creso_ssh::is_remote(path) {
            return self.save_remote(path, line_ending, encoding);
        }
        atomic_write_with_policy(path, read_only, |file| {
            self.write_encoded(line_ending, encoding, file)
        })
        .map_err(|err| match &err {
            CoreError::Io(io) => {
                UnrepresentableChar::from_io(io).map_or(err, CoreError::Unrepresentable)
            }
            _ => err,
        })
    }
}

impl DocumentTextSnapshot {
    /// Encodes the snapshot in memory and saves it on the SSH host of the remote `path`.
    ///
    /// The host only replaces the file once every byte arrived, so a dropped connection leaves
    /// the previous version in place and the tab keeps its unsaved changes.
    fn save_remote(
        &self,
        path: &Path,
        line_ending: LineEnding,
        encoding: TextEncoding,
    ) -> Result<(), CoreError> {
        let mut bytes = Vec::with_capacity(self.len());
        self.write_encoded(line_ending, encoding, &mut bytes)
            .map_err(|io| {
                UnrepresentableChar::from_io(&io)
                    .map_or(CoreError::Io(io), CoreError::Unrepresentable)
            })?;
        creso_ssh::ops::write(path, &bytes)?;
        Ok(())
    }
}

/// FNV-1a 64-bit offset basis.
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Folds `bytes` into the FNV-1a hash `hash`.
fn fnv1a(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME)
    })
}

fn write_crlf_chunk(chunk: &str, writer: &mut impl Write) -> std::io::Result<()> {
    let mut rest = chunk.as_bytes();
    while let Some(newline) = rest.iter().position(|byte| *byte == b'\n') {
        let (line, tail) = rest.split_at(newline);
        writer.write_all(line)?;
        writer.write_all(b"\r\n")?;
        rest = tail.get(1..).unwrap_or_default();
    }
    writer.write_all(rest)
}

#[cfg(test)]
mod tests;
