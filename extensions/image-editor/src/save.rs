//! Saving: encode the current pixels, write them next to the target, and move the file into
//! place. A saved file is as readable as any new file (#221); saving in place keeps the
//! original's permissions.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use creso_extension_api::editors::Effect;

use crate::doc::ImageDoc;
use crate::edit;
use crate::raster::{self, EditError};
use crate::types::RasterFormat;

/// Writes `bytes` to `target` through a temporary file in its folder. `keep` copies the
/// permissions of the file being replaced; otherwise the file gets the mode a new file gets
/// under the umask.
fn write_file(target: &Path, bytes: &[u8], keep: Option<fs::Permissions>) -> Result<(), EditError> {
    let folder = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut builder = tempfile::Builder::new();
    builder.prefix(".creso-image-").suffix(".tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // The same mode `File::create` asks for; the kernel applies the umask.
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut staged = builder.tempfile_in(folder)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    replace(staged, target, keep).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!("Could not replace the image: {error}"),
        )
    })?;
    Ok(())
}

/// Moves the synced `staged` file over `target`, with the permissions in `keep`.
#[cfg(not(windows))]
fn replace(
    staged: tempfile::NamedTempFile,
    target: &Path,
    keep: Option<fs::Permissions>,
) -> std::io::Result<()> {
    if let Some(permissions) = keep {
        fs::set_permissions(staged.path(), permissions)?;
    }
    staged
        .persist(target)
        .map(drop)
        .map_err(|error| error.error)
}

/// Moves the synced `staged` file over `target`, with the permissions in `keep`. The editor's
/// recovery journal keeps the original open, and `tempfile`'s `MoveFileExW` refuses to replace
/// an open file; `fs::rename` replaces it with POSIX semantics.
#[cfg(windows)]
fn replace(
    staged: tempfile::NamedTempFile,
    target: &Path,
    keep: Option<fs::Permissions>,
) -> std::io::Result<()> {
    // Clears the temporary attribute before `keep` may set the read-only one.
    let staged = staged
        .into_temp_path()
        .keep()
        .map_err(|error| error.error)?;
    let moved = keep
        .map_or(Ok(()), |permissions| {
            fs::set_permissions(&staged, permissions)
        })
        .and_then(|()| fs::rename(&staged, target));
    if moved.is_err() {
        // Nothing replaced the target; the staged copy is only litter now, and the move's error
        // is the one to report.
        drop(fs::remove_file(&staged));
    }
    moved
}

/// Whether `a` and `b` name the same file (as given, or after resolving links).
fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (fs::canonicalize(a), fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// `bytes` as a short size, for example `1.4 MB`.
pub(crate) fn byte_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["bytes", "KB", "MB", "GB"];
    let mut value = num_traits::cast::<u64, f64>(bytes).unwrap_or_default();
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    let name = UNITS.get(unit).copied().unwrap_or("bytes");
    if unit == 0 {
        format!("{bytes} {name}")
    } else {
        format!("{value:.1} {name}")
    }
}

impl ImageDoc {
    /// Writes the image to `path` (its own file when `None`). Afterwards the document belongs to
    /// that file.
    pub(crate) fn save(&mut self, path: Option<&str>) -> Result<Effect, EditError> {
        let target = path.map_or_else(|| self.path.clone(), PathBuf::from);
        if RasterFormat::from_path(&target) != Some(self.format) {
            return Err(EditError::TargetFormat(self.format.extension()));
        }
        let in_place = same_file(&target, &self.path);
        if in_place && !self.is_dirty() {
            return Ok(Effect {
                dirty: Some(false),
                ..Effect::default()
            });
        }
        let edits = self.history.applied();
        let bytes = raster::encode(
            self.current(),
            edit::encoding(self.format, edits),
            self.profile.as_deref(),
        )?;
        let written = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if edit::only_recompresses(edits) && written >= self.file_bytes {
            return Err(EditError::AlreadyCompressed);
        }
        let resized = edits
            .iter()
            .any(|edit| matches!(edit, edit::Op::Resize { .. }));
        // In place through a link, the file it points to is written, so the link stays.
        let destination = if in_place {
            fs::canonicalize(&self.path).unwrap_or_else(|_| target.clone())
        } else {
            target.clone()
        };
        let keep = if in_place {
            fs::metadata(&destination)
                .ok()
                .map(|meta| meta.permissions())
        } else {
            None
        };
        write_file(&destination, &bytes, keep)?;
        let before = self.file_bytes;
        self.path = target;
        self.file_bytes = written;
        self.history.mark_saved();
        Ok(Effect {
            layout: Some(self.layout()),
            dirty: Some(false),
            message: resized.then(|| {
                format!(
                    "Saved image · {} → {}",
                    byte_size(before),
                    byte_size(written)
                )
            }),
            ..Effect::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        assert_eq!(byte_size(999), "999 bytes");
        assert_eq!(byte_size(1_400_000), "1.4 MB");
        assert_eq!(byte_size(2_500), "2.5 KB");
    }
}
