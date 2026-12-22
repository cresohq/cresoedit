use std::collections::HashSet;
use std::fs;
use std::io::{Error, ErrorKind};
use std::path::Path;

use creso_core::{
    CoreError, Document, DocumentId, LanguageId, LineEnding, ensure_unchanged_on_disk,
};

use super::{
    Reload, accept_open_doc_reload, affected_path, protected_buffer, reconcile_reload, save_block,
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
    let mut doc = Document::new_scratch(DocumentId::new(1), "note", LanguageId::PlainText, content);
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
fn raster_image_reload_updates_size_without_text_change() -> Result<(), Box<dyn std::error::Error>>
{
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

#[test]
fn reconcile_reload_keeps_tab_document_id_when_backup_carries_placeholder_id() {
    let path = Path::new("/repo/lib.rs");
    let mut open_tab = Document::new_scratch(
        DocumentId::new(7),
        "lib.rs",
        LanguageId::Rust,
        "fn a() {}\n",
    );
    open_tab.rebind_path(path.to_path_buf());

    // Unsaved-tab restore builds documents with placeholder id 0 before placing them.
    let mut restored_backup = Document::new_scratch(
        DocumentId::new(0),
        "lib.rs",
        LanguageId::PlainText,
        "fn a() {}\n",
    );
    restored_backup.rebind_path(path.to_path_buf());
    restored_backup.sync_content("fn a() { restored(); }\n");
    assert!(restored_backup.is_dirty());

    assert_eq!(
        reconcile_reload(&mut open_tab, path, Ok(restored_backup)),
        Reload::Updated { text_changed: true },
    );
    assert_eq!(open_tab.id(), DocumentId::new(7));
    assert_eq!(open_tab.language(), LanguageId::Rust);
    assert_eq!(open_tab.text(), "fn a() { restored(); }\n");
    assert!(open_tab.is_dirty());
}

#[test]
fn a_rewrite_with_the_saved_text_keeps_unsaved_edits_savable() {
    let path = Path::new("/repo/note.txt");
    let mut doc = document("/repo/note.txt", "saved\n");
    doc.sync_content("saved\nand edited\n");
    // A formatter, a branch switched there and back, or this tab's own save on an SSH host.
    assert_eq!(
        reconcile_reload(&mut doc, path, Ok(document("/repo/note.txt", "saved\n"))),
        Reload::Unchanged,
    );
    assert_eq!(doc.text(), "saved\nand edited\n");
    assert!(doc.is_dirty());
    // Other line endings are a change.
    assert_eq!(
        reconcile_reload(&mut doc, path, Ok(document("/repo/note.txt", "saved\r\n"))),
        Reload::Preserve,
    );
}

#[test]
fn a_rewrite_with_the_saved_text_can_be_saved_over() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("note.txt");
    fs::write(&path, "saved\n")?;
    let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
    doc.sync_content("saved\nand edited\n");
    let file = fs::File::options().write(true).open(&path)?;
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))?;
    assert!(ensure_unchanged_on_disk(&path, doc.disk_stamp()).is_err());

    let loaded = Document::reload(doc.id(), path.clone(), doc.reload_spec());
    assert_eq!(reconcile_reload(&mut doc, &path, loaded), Reload::Unchanged);
    ensure_unchanged_on_disk(&path, doc.disk_stamp())?;
    Ok(())
}
