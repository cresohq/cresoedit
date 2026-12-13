//! Where Save As writes a PDF tab, and what a text save must find on disk first.

use std::path::{Path, PathBuf};

use creso_core::{DiskStamp, Document};
use creso_extensions::paged_api::SaveTarget;

/// The stamp a save of `doc` to `target` must still find on disk, so another program's change is
/// not overwritten. Save As to another file has none, and neither has `config.toml`: the app
/// rewrites it itself after it is saved here and whenever a setting changes.
pub(super) fn expected_disk_stamp(
    doc: &Document,
    target: &Path,
    config_path: &Path,
) -> Option<DiskStamp> {
    doc.disk_stamp()
        .filter(|_| doc.path() == Some(target) && target != config_path)
}

/// Save As target for a PDF. The dialog confirmed replacing the chosen file; a name without
/// `.pdf` gets the extension (so the tab stays a PDF) and never replaces an existing file.
pub(super) fn pdf_save_as_target(chosen: PathBuf) -> SaveTarget {
    let is_pdf = chosen
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if is_pdf {
        return SaveTarget::SaveAs {
            path: chosen,
            overwrite: true,
        };
    }
    let mut name = chosen.into_os_string();
    name.push(".pdf");
    SaveTarget::SaveAs {
        path: PathBuf::from(name),
        overwrite: false,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_core::{Document, DocumentId};

    use super::{SaveTarget, expected_disk_stamp, pdf_save_as_target};

    #[test]
    fn only_saves_to_the_loaded_file_check_its_stamp() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("notes.txt");
        let config = dir.path().join("config.toml");
        #[expect(clippy::disallowed_methods, reason = "test setup")]
        let written = std::fs::write(&path, "one").and_then(|()| std::fs::write(&config, "x"));
        written?;
        let doc = Document::from_file(DocumentId::new(1), path.clone())?;
        assert!(expected_disk_stamp(&doc, &path, &config).is_some());
        assert_eq!(
            expected_disk_stamp(&doc, &dir.path().join("copy.txt"), &config),
            None
        );
        // The app rewrites its own config file, so saving it there is never refused.
        let doc = Document::from_file(DocumentId::new(2), config.clone())?;
        assert_eq!(expected_disk_stamp(&doc, &config, &config), None);
        Ok(())
    }

    #[test]
    fn pdf_save_as_keeps_the_extension_and_only_replaces_confirmed_files() {
        assert_eq!(
            pdf_save_as_target(PathBuf::from("/tmp/a.PDF")),
            SaveTarget::SaveAs {
                path: PathBuf::from("/tmp/a.PDF"),
                overwrite: true
            }
        );
        assert_eq!(
            pdf_save_as_target(PathBuf::from("/tmp/notes.txt")),
            SaveTarget::SaveAs {
                path: PathBuf::from("/tmp/notes.txt.pdf"),
                overwrite: false
            }
        );
    }
}
