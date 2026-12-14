//! Saving: a new PDF from the opened copy plus the edits, written next to the file and moved
//! into place. Links are followed, the file keeps its permissions, and the data reaches the disk
//! before the rename.

use std::path::{Path, PathBuf};

use creso_extension_api::editors::Effect;

use super::PdfEditor;

fn failed(error: &impl std::fmt::Display) -> String {
    format!("Could not write the PDF: {error}")
}

/// The file a save writes: the target of a link, so the link stays.
fn resolve(target: &Path) -> PathBuf {
    std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf())
}

impl PdfEditor {
    /// Writes the edited document to `path` (the open file when `None`). The edits stay on top
    /// of the opened copy; only the clean point moves.
    ///
    /// # Errors
    /// A user-facing message; nothing is replaced on failure.
    pub fn save(&mut self, path: Option<&str>) -> Result<Effect, String> {
        let target = path.map_or_else(|| self.path.clone(), PathBuf::from);
        let destination = resolve(&target);
        let directory = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let temporary = tempfile::Builder::new()
            .prefix(".creso-pdf-")
            .suffix(".pdf")
            .tempfile_in(directory)
            .map_err(|error| failed(&error))?;
        let (pages, markup) = self.edits.save_request();
        self.pdf.save(temporary.path(), &pages, &markup)?;
        let file = std::fs::File::open(temporary.path()).map_err(|error| failed(&error))?;
        file.sync_all().map_err(|error| failed(&error))?;
        // A new file is readable by everyone and writable by the owner (temporary files start
        // owner-only); elsewhere it keeps the permissions it was created with.
        #[cfg(unix)]
        let fresh = {
            use std::os::unix::fs::PermissionsExt as _;
            Some(std::fs::Permissions::from_mode(0o644))
        };
        #[cfg(not(unix))]
        let fresh = None;
        let permissions = std::fs::metadata(&destination)
            .map(|existing| existing.permissions())
            .ok()
            .or(fresh);
        if let Some(permissions) = permissions {
            std::fs::set_permissions(temporary.path(), permissions)
                .map_err(|error| failed(&error))?;
        }
        temporary
            .persist(&destination)
            .map_err(|error| failed(&error.error))?;
        self.path = target;
        self.edits.mark_saved();
        Ok(Effect {
            layout: Some(self.layout()),
            dirty: Some(false),
            ..Effect::default()
        })
    }
}
