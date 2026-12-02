use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::Path;

use creso_core::{CoreError, Document, DocumentId};

pub(super) fn affected_path<'a>(
    doc: &'a Document,
    root: &Path,
    paths: Option<&[String]>,
) -> Option<&'a Path> {
    let path = doc.path()?;
    let relative = path.strip_prefix(root).ok()?;
    paths
        .is_none_or(|paths| paths.iter().any(|entry| relative.starts_with(entry)))
        .then_some(path)
}

pub(super) fn protected_buffer(doc: &Document, saving_docs: &HashSet<DocumentId>) -> bool {
    doc.is_dirty() || saving_docs.contains(&doc.id())
}

pub(super) fn save_block(
    path: Option<&Path>,
    target: &Path,
    active_root: Option<&Path>,
    stale: bool,
) -> Option<&'static str> {
    if active_root.is_some_and(|root| target.starts_with(root)) {
        Some("Wait for the Git operation to finish before saving.")
    } else if stale && path == Some(target) {
        Some("This file changed on disk. Save As to keep your edits in a separate file.")
    } else {
        None
    }
}

/// Whether a filesystem-watcher disk reload should apply to open editors.
///
/// Reloads started before a Git worktree operation (branch switch, discard, …) or while one is
/// still running must be ignored — otherwise mid-checkout snapshots can close tabs or paint the
/// previous branch's contents after the intentional worktree reload has already finished.
pub(crate) const fn accept_open_doc_reload(
    started_epoch: u64,
    current_epoch: u64,
    git_busy: bool,
) -> bool {
    !git_busy && started_epoch == current_epoch
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reload {
    Ignore,
    Updated { text_changed: bool },
    Close,
    Preserve,
}

pub(super) fn reconcile_reload(
    doc: &mut Document,
    path: &Path,
    loaded: Result<Document, CoreError>,
) -> Reload {
    if doc.path() != Some(path) {
        return Reload::Ignore;
    }
    if doc.is_dirty() {
        return Reload::Preserve;
    }
    match loaded {
        Ok(mut loaded) => {
            let text_changed = doc.rope() != loaded.rope();
            loaded.set_language(doc.language());
            *doc = loaded;
            Reload::Updated { text_changed }
        }
        Err(CoreError::Io(error)) if error.kind() == ErrorKind::NotFound => Reload::Close,
        Err(_) => Reload::Preserve,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::io::{Error, ErrorKind};
    use std::path::Path;

    use creso_core::{CoreError, Document, DocumentId, LanguageId, LineEnding};

    use super::{
        Reload, accept_open_doc_reload, affected_path, protected_buffer, reconcile_reload,
        save_block,
    };

    /// Minimal valid 1×1 PNG.
    #[rustfmt::skip]
    const TINY_PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xA7, 0x35, 0x81, 0x84, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    fn document(path: &str, content: &str) -> Document {
        let mut doc =
            Document::new_scratch(DocumentId::new(1), "note", LanguageId::PlainText, content);
        doc.rebind_path(path.into());
        doc
    }

    #[test]
    fn tree_operations_cover_the_repo_and_discard_only_covers_selected_paths() {
        let root = Path::new("/repo");
        let doc = document("/repo/src/note.txt", "text");
        let adjacent = document("/repo/src-other/note.txt", "text");
        let outside = document("/repo-other/src/note.txt", "text");
        let untitled = Document::new_untitled(DocumentId::new(2), 1, LanguageId::PlainText);
        let selection = ["src/".to_owned()];
        let single_file = ["src/note.txt".to_owned()];
        assert_eq!(affected_path(&doc, root, None), doc.path());
        assert_eq!(affected_path(&doc, root, Some(&selection)), doc.path());
        assert_eq!(affected_path(&doc, root, Some(&single_file)), doc.path());
        assert!(affected_path(&adjacent, root, Some(&selection)).is_none());
        assert!(affected_path(&outside, root, None).is_none());
        assert!(affected_path(&untitled, root, None).is_none());
    }

    #[test]
    fn unsaved_text_line_endings_and_in_progress_writes_protect_buffers() {
        let mut doc = document("/repo/note.txt", "text\n");
        assert!(!protected_buffer(&doc, &HashSet::new()));
        assert!(protected_buffer(&doc, &HashSet::from([doc.id()])));
        doc.sync_content("unsaved text\n");
        assert!(protected_buffer(&doc, &HashSet::new()));
        doc.sync_content("text\n");
        doc.toggle_line_ending();
        doc.sync_content("text\n");
        assert!(protected_buffer(&doc, &HashSet::new()));
    }

    #[test]
    fn stale_buffers_cannot_overwrite_the_git_result_but_can_be_saved_elsewhere() {
        let original = Path::new("/repo/note.txt");
        let separate = Path::new("/other/note.txt");
        let root = Some(Path::new("/repo"));
        assert!(save_block(Some(original), original, None, true).is_some());
        assert!(save_block(Some(original), separate, None, true).is_none());
        assert!(save_block(None, original, root, false).is_some());
        assert!(save_block(None, separate, root, false).is_none());
        assert!(save_block(Some(original), original, None, false).is_none());
    }

    #[test]
    fn edits_made_during_git_survive_replacement_and_deletion() {
        let path = "/repo/note.txt";
        let mut doc = document(path, "base");
        doc.sync_content("typed during Git");
        assert_eq!(
            reconcile_reload(
                &mut doc,
                Path::new(path),
                Ok(document(path, "changed on disk"))
            ),
            Reload::Preserve,
        );
        assert_eq!(
            reconcile_reload(
                &mut doc,
                Path::new(path),
                Err(Error::from(ErrorKind::NotFound).into())
            ),
            Reload::Preserve,
        );
        assert_eq!(doc.text(), "typed during Git");
        assert!(doc.is_dirty());
    }

    #[test]
    fn watcher_reloads_are_ignored_across_git_worktree_epochs() {
        assert!(accept_open_doc_reload(3, 3, false));
        assert!(!accept_open_doc_reload(3, 4, false));
        assert!(!accept_open_doc_reload(3, 3, true));
        assert!(!accept_open_doc_reload(2, 3, true));
    }

    #[test]
    fn clean_buffers_reload_close_or_stay_open_according_to_disk_result() {
        let path = "/repo/note.txt";
        let mut doc = document(path, "base\n");
        doc.set_language(LanguageId::Rust);
        assert_eq!(
            reconcile_reload(&mut doc, Path::new(path), Ok(document(path, "base\r\n"))),
            Reload::Updated {
                text_changed: false
            },
        );
        assert_eq!(doc.line_ending(), LineEnding::Crlf);
        assert_eq!(doc.language(), LanguageId::Rust);
        assert_eq!(
            reconcile_reload(&mut doc, Path::new(path), Ok(document(path, "updated\n"))),
            Reload::Updated { text_changed: true },
        );
        assert_eq!(doc.text(), "updated\n");
        assert!(!doc.is_dirty());
        let unreadable = CoreError::Io(Error::from(ErrorKind::InvalidData));
        assert_eq!(
            reconcile_reload(&mut doc, Path::new(path), Err(unreadable)),
            Reload::Preserve
        );
        assert_eq!(
            reconcile_reload(
                &mut doc,
                Path::new("/repo/former.txt"),
                Err(Error::from(ErrorKind::NotFound).into())
            ),
            Reload::Ignore,
        );
        assert_eq!(
            reconcile_reload(
                &mut doc,
                Path::new(path),
                Err(Error::from(ErrorKind::NotFound).into())
            ),
            Reload::Close,
        );
    }

    #[test]
    fn raster_image_reload_updates_size_without_text_change()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("preview.png");
        fs::write(&path, TINY_PNG)?;
        let mut doc = Document::from_image_file(DocumentId::new(1), path.clone())?;
        let first_size = doc.byte_size();

        // Append a comment chunk so bytes change while pixels stay 1×1.
        let mut replaced = TINY_PNG.to_vec();
        replaced.extend_from_slice(b"tEXtComment\0cache-bust");
        fs::write(&path, &replaced)?;
        let loaded = Document::from_image_file(doc.id(), path.clone())?;
        assert_ne!(loaded.byte_size(), first_size);

        assert_eq!(
            reconcile_reload(&mut doc, &path, Ok(loaded)),
            Reload::Updated {
                text_changed: false
            },
        );
        assert_eq!(doc.byte_size(), u64::try_from(replaced.len())?);
        assert!(doc.is_image());
        Ok(())
    }
}
