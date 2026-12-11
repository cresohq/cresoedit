//! Writing an edited paged document: temp output next to the destination, then atomic rename.
//! A destination path that is not valid UTF-8 is staged in the session's scratch directory first.

use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use creso_extension_api::paged::{
    MAX_MARKUP, Markup, PageListError, PagedRequest, PagedResponse, SavePage, validate_page_list,
};
use tempfile::NamedTempFile;

use super::session::PagedSession;
use super::{Fingerprint, MAX_DOCUMENT_BYTES};
use crate::ExtensionError;
use crate::staging::staged_file_in;

const STAGED_PREFIX: &str = ".creso-save-";

/// Where a save goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveTarget {
    /// Replace the opened file (through symlinks), if it did not change since it was opened.
    InPlace,
    /// Write a new file.
    SaveAs {
        /// Destination.
        path: PathBuf,
        /// Whether the user confirmed replacing an existing file.
        overwrite: bool,
    },
}

impl PagedSession {
    /// Writes the document with `pages` in order and `markup` added, then returns the path that
    /// was written. Reopen a session from that path afterwards.
    ///
    /// # Errors
    /// Fails for invalid edits, a changed original ([`ExtensionError::Conflict`]), an existing
    /// destination without confirmation, extension errors, or I/O errors.
    pub fn save(
        &mut self,
        pages: Vec<SavePage>,
        markup: Vec<Markup>,
        target: &SaveTarget,
    ) -> Result<PathBuf, ExtensionError> {
        let page_count = self.page_count();
        validate_page_list(&pages, page_count).map_err(page_list_error)?;
        if markup.len() > MAX_MARKUP || !markup.iter().all(|mark| mark.is_valid(page_count)) {
            return Err(ExtensionError::Provider("Invalid highlights".into()));
        }
        let (destination, permissions) = match target {
            SaveTarget::InPlace => {
                self.check_unchanged()?;
                let destination = fs::canonicalize(self.path())?;
                let permissions = fs::metadata(&destination)?.permissions();
                (destination, Some(permissions))
            }
            SaveTarget::SaveAs { path, overwrite } => {
                if !overwrite && fs::symlink_metadata(path).is_ok() {
                    return Err(name_taken());
                }
                // Replacing a file keeps its permissions; a new file gets the default mode.
                let existing = fs::metadata(path)
                    .ok()
                    .filter(|metadata| *overwrite && metadata.is_file())
                    .map(|metadata| metadata.permissions());
                (path.clone(), existing)
            }
        };
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        // A file that is replaced stays owner-only until it gets the old permissions back, so a
        // private document is never readable by others in between.
        let staged = if permissions.is_some() {
            tempfile::Builder::new()
                .prefix(STAGED_PREFIX)
                .suffix(".pdf")
                .tempfile_in(parent)?
        } else {
            staged_file_in(parent, STAGED_PREFIX, ".pdf")?
        };
        // The extension may replace the staged file instead of writing into it, so the mode is
        // set again after it finished.
        let permissions = match permissions {
            Some(permissions) => permissions,
            None => staged.as_file().metadata()?.permissions(),
        };
        // Paths travel as JSON strings. When the destination's path is not valid UTF-8, the
        // extension writes into the session's scratch directory and the host copies the result.
        let scratch = match staged.path().to_str() {
            Some(_) => None,
            None => Some(
                tempfile::Builder::new()
                    .prefix("save-")
                    .suffix(".pdf")
                    .tempfile_in(self.scratch_dir()?)?
                    .into_temp_path(),
            ),
        };
        let output = scratch.as_deref().unwrap_or_else(|| staged.path());
        let response = self.call(
            |id| PagedRequest::Save {
                id,
                output: output.to_owned(),
                pages,
                markup,
            },
            self.tool_timeouts().save,
        )?;
        if !matches!(response, PagedResponse::Saved { .. }) {
            self.fail();
            return Err(ExtensionError::InvalidResponse);
        }
        let written = fs::symlink_metadata(output)?;
        if !written.is_file() || written.len() == 0 || written.len() > MAX_DOCUMENT_BYTES {
            return Err(ExtensionError::InvalidResponse);
        }
        if let Some(scratch) = scratch {
            copy_into(&scratch, staged.as_file(), written.len())?;
        }
        fs::set_permissions(staged.path(), permissions)?;
        staged.as_file().sync_all()?;
        if *target == SaveTarget::InPlace {
            // The extension may run for a while; check again right before replacing the file.
            self.check_unchanged()?;
        }
        publish(staged, &destination, target)?;
        // In place, the tab keeps the path it was opened with (even through a symlink).
        Ok(match target {
            SaveTarget::InPlace => self.path().to_owned(),
            SaveTarget::SaveAs { .. } => destination,
        })
    }

    fn check_unchanged(&self) -> Result<(), ExtensionError> {
        match Fingerprint::of(self.path()) {
            Ok(current) if current == self.fingerprint() => Ok(()),
            Ok(_) => Err(ExtensionError::Conflict),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(ExtensionError::Conflict),
            Err(error) => Err(error.into()),
        }
    }

    const fn tool_timeouts(&self) -> super::Timeouts {
        self.tool_ref().timeouts()
    }
}

fn publish(
    staged: NamedTempFile,
    destination: &Path,
    target: &SaveTarget,
) -> Result<(), ExtensionError> {
    let replace = match target {
        SaveTarget::InPlace => true,
        SaveTarget::SaveAs { overwrite, .. } => *overwrite,
    };
    if replace {
        staged.persist(destination).map_err(|error| error.error)?;
        return Ok(());
    }
    match staged.persist_noclobber(destination) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Err(name_taken()),
        Err(error) => Err(error.error.into()),
    }
}

/// Copies the `len` bytes the extension wrote at `source` into the empty staged file.
fn copy_into(source: &Path, mut staged: &fs::File, len: u64) -> Result<(), ExtensionError> {
    let copied = io::copy(&mut fs::File::open(source)?.take(len), &mut staged)?;
    if copied == len {
        Ok(())
    } else {
        Err(ExtensionError::InvalidResponse)
    }
}

fn name_taken() -> ExtensionError {
    ExtensionError::Provider("A file with this name already exists".into())
}

fn page_list_error(error: PageListError) -> ExtensionError {
    ExtensionError::Provider(
        match error {
            PageListError::Empty => "A document needs at least one page",
            PageListError::OutOfRange(_) | PageListError::Duplicate(_) => "Invalid page list",
        }
        .into(),
    )
}
