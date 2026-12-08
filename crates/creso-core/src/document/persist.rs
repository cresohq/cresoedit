//! Structurally shared text snapshots and atomic, streaming file persistence.

use std::borrow::Cow;
use std::fs::{self, File, Permissions};
use std::io::{BufWriter, ErrorKind, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use ropey::Rope;

use super::LineEnding;
use crate::CoreError;

/// Cheap, `Send`-safe O(1) structurally shared snapshot of a [`super::Document`]'s rope buffer.
///
/// Allows capturing open tab contents on the UI thread without copying strings, then materializing
/// or streaming them on a background executor thread (identifier completion scanning, saving).
#[derive(Debug, Clone, Default)]
pub struct DocumentTextSnapshot(pub(super) Rope);

impl DocumentTextSnapshot {
    /// Builds a snapshot from `\n`-normalized text (for example, text echoed back by an extension).
    #[must_use]
    pub fn from_normalized(text: &str) -> Self {
        Self(Rope::from_str(text))
    }

    /// Materializes the snapshot into a contiguous UTF-8 string (intended for background threads).
    #[must_use]
    pub fn into_string(self) -> String {
        self.0.to_string()
    }

    /// Returns the normalized byte length of the snapshot.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` when the snapshot holds no text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.len() == 0
    }

    /// Returns the number of `\n` line feeds in the snapshot in O(1).
    #[must_use]
    pub fn line_feed_count(&self) -> usize {
        self.0.len_lines(ropey::LineType::LF).saturating_sub(1)
    }

    /// Returns a stable 64-bit FNV-1a hash of the text, the same in every build and on every
    /// platform. O(n): call it on a background thread.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        self.0.chunks().fold(FNV_OFFSET_BASIS, |hash, chunk| {
            fnv1a(hash, chunk.as_bytes())
        })
    }

    /// Returns the on-disk byte length after encoding with `line_ending`.
    #[must_use]
    pub fn encoded_len(&self, line_ending: LineEnding) -> usize {
        match line_ending {
            LineEnding::Lf => self.len(),
            LineEnding::Crlf => self.len().saturating_add(self.line_feed_count()),
        }
    }

    /// Streams the snapshot chunk by chunk into `writer`, encoding line endings on the fly so a
    /// large document is never materialized as one contiguous string.
    ///
    /// # Errors
    ///
    /// Returns any error reported by `writer`.
    pub fn write_encoded(
        &self,
        line_ending: LineEnding,
        writer: &mut impl Write,
    ) -> std::io::Result<()> {
        for chunk in self.0.chunks() {
            match line_ending {
                LineEnding::Lf => writer.write_all(chunk.as_bytes())?,
                LineEnding::Crlf => write_crlf_chunk(chunk, writer)?,
            }
        }
        Ok(())
    }

    /// Atomically writes the encoded snapshot to `path` (see [`atomic_write_with`]).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::DanglingSymlink`] if `path` is a symlink to a missing file, or
    /// [`CoreError::Io`] if writing the temporary file, syncing, or renaming fails.
    pub fn save_to(&self, path: &Path, line_ending: LineEnding) -> Result<(), CoreError> {
        atomic_write_with(path, |file| self.write_encoded(line_ending, file))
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

/// Writes `bytes` to a sibling temporary file, syncs it, and atomically renames it into place
/// (see [`atomic_write_with`] for permissions and symlinks).
///
/// # Errors
///
/// Returns [`CoreError::DanglingSymlink`] if `path` is a symlink to a missing file, or
/// [`CoreError::Io`] if any filesystem operation fails.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    atomic_write_with(path, |file| file.write_all(bytes))
}

/// Streams content produced by `write` into a sibling temporary file, syncs it, and atomically
/// renames it into place. The temporary file is removed again if any step fails.
///
/// An existing file keeps its permission bits, and a symlink is written through: its target is
/// replaced and the link itself stays a link. A new file gets the default permissions.
///
/// # Errors
///
/// Returns [`CoreError::DanglingSymlink`] if `path` is a symlink whose target does not exist
/// (nothing is written), or [`CoreError::Io`] if any filesystem operation (or `write`) fails.
pub fn atomic_write_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>,
) -> Result<(), CoreError> {
    let target = SaveTarget::resolve(path)?;
    let path = target.path.as_ref();
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |dur| dur.as_nanos());
    let temp_name = format!(".{file_name}.creso-tmp-{}-{nanos}", std::process::id());
    let temp_path = parent.join(temp_name);

    let write_result = (|| -> Result<(), std::io::Error> {
        let mut writer = BufWriter::with_capacity(256 * 1024, File::create(&temp_path)?);
        write(&mut writer)?;
        let file = writer
            .into_inner()
            .map_err(std::io::IntoInnerError::into_error)?;
        if let Some(permissions) = target.permissions {
            file.set_permissions(permissions)?;
        }
        file.sync_all()?;
        fs::rename(&temp_path, path)?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(CoreError::Io(err));
    }

    Ok(())
}

/// The file an atomic save replaces, and the permissions the replacement gets.
struct SaveTarget<'a> {
    /// The regular file to replace: `path` itself, or a symlink's resolved target.
    path: Cow<'a, Path>,
    /// Permissions of the existing file, or `None` for a new file (default permissions).
    permissions: Option<Permissions>,
}

impl<'a> SaveTarget<'a> {
    /// Resolves `path` with one `lstat` for a regular or missing file; symlinks cost more.
    fn resolve(path: &'a Path) -> Result<Self, CoreError> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    path: Cow::Borrowed(path),
                    permissions: None,
                });
            }
            Err(err) => return Err(CoreError::Io(err)),
        };
        if !meta.file_type().is_symlink() {
            return Ok(Self {
                path: Cow::Borrowed(path),
                permissions: Some(meta.permissions()),
            });
        }
        let resolved = fs::canonicalize(path).map_err(|source| {
            if source.kind() == ErrorKind::NotFound {
                CoreError::DanglingSymlink {
                    link: path.to_path_buf(),
                    source,
                }
            } else {
                CoreError::Io(source)
            }
        })?;
        let permissions = fs::metadata(&resolved)?.permissions();
        Ok(Self {
            path: Cow::Owned(resolved),
            permissions: Some(permissions),
        })
    }
}

#[cfg(test)]
mod tests;
