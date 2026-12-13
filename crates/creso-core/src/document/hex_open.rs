//! Opening files as hex tabs, and reloading a tab in the same form it was opened in.

use std::path::PathBuf;

use super::{Document, DocumentId, remote_preview_unsupported};
use crate::encoding::{DecodeError, OpenEncoding, TextEncoding};
use crate::{CoreError, FileKind};

/// How a tab reads its file again after another program changed it: text in the encoding it
/// had, or the raw bytes of a hex tab (only the size is read; the tab pages the bytes itself).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReloadSpec {
    encoding: TextEncoding,
    hex: bool,
    workbook: bool,
    custom: bool,
}

impl Document {
    /// Opens a file by path only for a hex tab, which reads its bytes in pages.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] for remote paths and paths that are not readable regular files.
    pub fn from_hex_file(id: DocumentId, path: PathBuf) -> Result<Self, CoreError> {
        if creso_ssh::is_remote(&path) {
            return Err(CoreError::Io(remote_preview_unsupported()));
        }
        Self::from_viewer_file(id, path, FileKind::Hex)
    }

    /// Loads a file like [`Self::from_file`]; with `hex`, a file that looks binary opens as a
    /// hex tab instead of failing. Recognized formats (images, PDF, video) never do.
    ///
    /// # Errors
    ///
    /// As [`Self::from_file`] (including [`DecodeError::Binary`] without `hex`).
    pub fn from_file_or_hex(id: DocumentId, path: PathBuf, hex: bool) -> Result<Self, CoreError> {
        match Self::from_file(id, path.clone()) {
            Err(CoreError::Decode(DecodeError::Binary)) if hex && !creso_ssh::is_remote(&path) => {
                Self::from_hex_file(id, path)
            }
            loaded => loaded,
        }
    }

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
            hex: self.kind.is_hex(),
            workbook: self.kind.is_workbook(),
            custom: self.kind.is_custom(),
        }
    }

    /// Reads `path` again as `spec` says: a hex or workbook tab stays one, a text tab keeps its
    /// encoding unless the bytes clearly changed it.
    ///
    /// # Errors
    ///
    /// As [`Self::from_hex_file`] or [`Self::from_file_with`].
    pub fn reload(id: DocumentId, path: PathBuf, spec: ReloadSpec) -> Result<Self, CoreError> {
        if spec.hex {
            Self::from_hex_file(id, path)
        } else if spec.workbook {
            Self::from_workbook_file(id, path)
        } else if spec.custom {
            Self::from_custom_file(id, path)
        } else {
            Self::from_file_with(id, path, OpenEncoding::Prefer(spec.encoding))
        }
    }
}
