//! What a text save must find on disk first.

use std::path::Path;

use creso_core::{DiskStamp, Document};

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

#[cfg(test)]
mod tests {
    use creso_core::{Document, DocumentId};

    use super::expected_disk_stamp;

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
}
