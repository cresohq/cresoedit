//! Opening files by path only for tabs that read them themselves (workbooks, extension
//! editors), and reloading a tab in the same form it was opened in.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use super::{Document, DocumentId, remote_preview_unsupported};
use crate::encoding::{OpenEncoding, TextEncoding};
use crate::{CoreError, FileKind};

/// Avoid loading a large binary into the text editor just to route it to a viewer.
pub(super) fn read_local(path: &Path, encoding: OpenEncoding) -> Result<Vec<u8>, CoreError> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let mut bytes = Vec::new();
    if size > 1024 * 1024 && matches!(encoding, OpenEncoding::Detect) {
        file.by_ref()
            .take(crate::encoding::SAMPLE_BYTES as u64)
            .read_to_end(&mut bytes)?;
        if crate::encoding::binary_prefix(&bytes) {
            return Err(crate::DecodeError::Binary.into());
        }
    }
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// How a tab reads its file again after another program changed it: text in the encoding it
/// had, or by path only for a tab that reads the file itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReloadSpec {
    encoding: TextEncoding,
    workbook: bool,
    custom: bool,
}

impl Document {
    /// Opens a workbook by path only; the workbook tab reads its sheets.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] for remote paths and paths that are not readable regular files.
    pub fn from_workbook_file(id: DocumentId, path: PathBuf) -> Result<Self, CoreError> {
        if creso_ssh::is_remote(&path) {
            return Err(CoreError::Io(remote_preview_unsupported()));
        }
        Self::from_viewer_file(id, path, FileKind::Workbook)
    }

    /// Opens a file by path only for an extension's custom editor, which reads it itself.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] for remote paths and paths that are not readable regular files.
    pub fn from_custom_file(id: DocumentId, path: PathBuf) -> Result<Self, CoreError> {
        if creso_ssh::is_remote(&path) {
            return Err(CoreError::Io(remote_preview_unsupported()));
        }
        Self::from_viewer_file(id, path, FileKind::Custom)
    }

    /// How [`Self::reload`] should read this document's file again.
    pub const fn reload_spec(&self) -> ReloadSpec {
        ReloadSpec {
            encoding: self.encoding,
            workbook: self.kind.is_workbook(),
            custom: self.kind.is_custom(),
        }
    }

    /// Reads `path` again as `spec` says: a workbook or extension editor tab stays one, a text
    /// tab keeps its encoding unless the bytes clearly changed it.
    ///
    /// # Errors
    ///
    /// As [`Self::from_workbook_file`], [`Self::from_custom_file`] or [`Self::from_file_with`].
    pub fn reload(id: DocumentId, path: PathBuf, spec: ReloadSpec) -> Result<Self, CoreError> {
        if spec.workbook {
            Self::from_workbook_file(id, path)
        } else if spec.custom {
            Self::from_custom_file(id, path)
        } else {
            Self::from_file_with(id, path, OpenEncoding::Prefer(spec.encoding))
        }
    }
}

#[cfg(test)]
mod tests;
