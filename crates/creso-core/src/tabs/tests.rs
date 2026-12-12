use std::error::Error;
use std::fs;

use tempfile::tempdir;

use super::{OpenOutcome, TabManager};
use crate::{Document, DocumentId, LanguageId};

#[test]
fn opening_same_file_twice_focuses_existing_tab() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path_a = dir.path().join("a.rs");
    let path_b = dir.path().join("b.ts");
    fs::write(&path_a, "fn a() {}\n")?;
    fs::write(&path_b, "export const b = 1;\n")?;

    let mut tabs = TabManager::new();
    let OpenOutcome::Opened(id_a) = tabs.open_file(path_a.clone())? else {
        return Err("expected Opened for a.rs".into());
    };
    let OpenOutcome::Opened(_id_b) = tabs.open_file(path_b)? else {
        return Err("expected Opened for b.ts".into());
    };
    assert_eq!(tabs.documents().len(), 2);
    assert_eq!(tabs.active_index(), Some(1));

    let outcome = tabs.open_file(path_a.clone())?;
    assert_eq!(outcome, OpenOutcome::FocusedExisting(id_a));
    assert_eq!(tabs.documents().len(), 2);
    assert_eq!(tabs.active_index(), Some(0));
    assert_eq!(tabs.document_id_for_path(&path_a), Some(id_a));
    assert_eq!(
        tabs.document_id_for_path(&dir.path().join("missing.rs")),
        None
    );
    Ok(())
}

#[test]
fn clear_drops_all_tabs_but_keeps_id_counters() {
    let mut tabs = TabManager::new();
    let first = tabs.new_untitled(LanguageId::Rust);
    let _second = tabs.new_untitled(LanguageId::TypeScript);
    assert_eq!(tabs.documents().len(), 2);
    assert!(tabs.active_index().is_some());

    tabs.clear();
    assert!(tabs.documents().is_empty());
    assert_eq!(tabs.active_index(), None);
    assert!(tabs.recent_documents().is_empty());

    let next = tabs.new_untitled(LanguageId::Markdown);
    assert_ne!(next, first);
    assert_eq!(tabs.documents().len(), 1);
    assert_eq!(tabs.active_index(), Some(0));
}

#[test]
fn closing_tabs_preserves_valid_active_index() {
    let mut tabs = TabManager::new();
    let id1 = tabs.new_untitled(LanguageId::Rust);
    let id2 = tabs.new_untitled(LanguageId::Php);
    let id3 = tabs.new_untitled(LanguageId::TypeScript);
    assert_eq!(tabs.active_index(), Some(2));

    // Close middle tab while last tab is active -> active shifts left to remain on id3.
    assert!(tabs.close_by_id(id2).is_some());
    assert_eq!(tabs.active_document().map(Document::id), Some(id3));

    // Close active last tab -> falls back to id1.
    assert!(tabs.close_by_id(id3).is_some());
    assert_eq!(tabs.active_document().map(Document::id), Some(id1));

    // Close remaining tab -> None.
    assert!(tabs.close_by_id(id1).is_some());
    assert!(tabs.active_document().is_none());
}

#[test]
fn next_and_prev_wrap_cleanly() {
    let mut tabs = TabManager::new();
    let id1 = tabs.new_untitled(LanguageId::Rust);
    let id2 = tabs.new_untitled(LanguageId::Python);

    assert_eq!(tabs.active_document().map(Document::id), Some(id2));
    tabs.next_tab();
    assert_eq!(tabs.active_document().map(Document::id), Some(id1));
    tabs.prev_tab();
    assert_eq!(tabs.active_document().map(Document::id), Some(id2));
}

#[test]
fn rename_and_delete_helpers_track_files_and_parent_directories() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let sub = dir.path().join("src");
    fs::create_dir_all(&sub)?;
    let file_a = sub.join("alpha.rs");
    let file_b = dir.path().join("readme.md");
    fs::write(&file_a, "fn alpha() {}\n")?;
    fs::write(&file_b, "# Hello\n")?;

    let mut tabs = TabManager::new();
    let OpenOutcome::Opened(id_a) = tabs.open_file(file_a.clone())? else {
        return Err("expected Opened for alpha.rs".into());
    };
    let OpenOutcome::Opened(id_b) = tabs.open_file(file_b)? else {
        return Err("expected Opened for readme.md".into());
    };

    // Rename single file changing extension updates language & path while preserving dirty flag.
    if let Some(doc) = tabs.document_mut(id_a) {
        doc.sync_content("export const a = 1;\n");
    }
    let renamed_file = sub.join("alpha.ts");
    let updated = tabs.update_paths_after_rename(&file_a, &renamed_file);
    assert_eq!(updated, vec![(id_a, LanguageId::TypeScript)]);
    let doc_a = tabs.document(id_a).ok_or("missing doc_a")?;
    assert_eq!(doc_a.path(), Some(renamed_file.as_path()));
    assert!(doc_a.is_dirty());

    // Rename parent folder updates nested file paths without touching siblings.
    let renamed_sub = dir.path().join("lib");
    let updated_dir = tabs.update_paths_after_rename(&sub, &renamed_sub);
    assert_eq!(updated_dir, vec![(id_a, LanguageId::TypeScript)]);
    let expected_nested = renamed_sub.join("alpha.ts");
    assert_eq!(
        tabs.document(id_a).and_then(Document::path),
        Some(expected_nested.as_path())
    );

    assert_eq!(tabs.documents_under_path(&renamed_sub), vec![id_a]);
    assert!(!tabs.documents_under_path(&renamed_sub).contains(&id_b));
    Ok(())
}

#[test]
fn recent_documents_tracks_most_recently_used_order() {
    let mut tabs = TabManager::new();
    let id1 = tabs.new_untitled(LanguageId::Rust);
    let id2 = tabs.new_untitled(LanguageId::TypeScript);
    let id3 = tabs.new_untitled(LanguageId::Markdown);

    let ids = |t: &TabManager| {
        t.recent_documents()
            .into_iter()
            .map(Document::id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&tabs), vec![id3, id2, id1]);

    assert!(tabs.select_by_id(id1));
    assert_eq!(ids(&tabs), vec![id1, id3, id2]);

    assert!(tabs.close_by_id(id3).is_some());
    assert_eq!(ids(&tabs), vec![id1, id2]);
}

#[test]
fn closed_tab_history_tracks_files_and_non_empty_untitled_lifo() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let a = dir.path().join("a.php");
    let b = dir.path().join("b.rs");
    fs::write(&a, "<?php\n")?;
    fs::write(&b, "fn main() {}\n")?;

    let mut tabs = TabManager::new();
    let OpenOutcome::Opened(id_a) = tabs.open_file(a.clone())? else {
        return Err("expected Opened for a.php".into());
    };
    let OpenOutcome::Opened(id_b) = tabs.open_file(b.clone())? else {
        return Err("expected Opened for b.rs".into());
    };
    let empty_untitled = tabs.new_untitled(LanguageId::PlainText);
    let filled_untitled = tabs.new_untitled(LanguageId::Php);
    if let Some(doc) = tabs.document_mut(filled_untitled) {
        doc.sync_content("<?php echo 1;");
    }

    for id in [id_a, empty_untitled, id_b, filled_untitled] {
        if let Some(doc) = tabs.close_by_id(id) {
            tabs.record_closed_tab(&doc, None);
        }
    }
    // Re-recording the same file deduplicates and moves it to the top.
    let OpenOutcome::Opened(id_a2) = tabs.open_file(a.clone())? else {
        return Err("expected Opened for a.php retry".into());
    };
    let view = crate::FileView {
        path: a.clone(),
        line: 12,
        column: 3,
        scroll_top: 240,
        ..crate::FileView::default()
    };
    if let Some(doc) = tabs.close_by_id(id_a2) {
        tabs.record_closed_tab(&doc, Some(view.clone()));
    }

    // Empty untitled was ignored; a.php was deduplicated to the top.
    assert_eq!(tabs.closed_tab_count(), 3);
    assert_eq!(
        tabs.recently_closed_paths().collect::<Vec<_>>(),
        [a.as_path(), b.as_path()]
    );
    let top = tabs.pop_closed_tab().ok_or("missing top entry")?;
    assert_eq!(top.path.as_deref(), Some(a.as_path()));
    assert_eq!(top.view, Some(view));
    let second = tabs.pop_closed_tab().ok_or("missing second entry")?;
    assert_eq!(second.path, None);
    assert_eq!(second.content.as_deref(), Some("<?php echo 1;"));
    assert_eq!(second.language, LanguageId::Php);
    let third = tabs.pop_closed_tab().ok_or("missing third entry")?;
    assert_eq!(third.path.as_deref(), Some(b.as_path()));
    assert!(tabs.pop_closed_tab().is_none());
    Ok(())
}

#[test]
fn registered_untitled_tabs_reserve_their_number() {
    let mut tabs = TabManager::new();
    let restored = Document::new_untitled_named(DocumentId::new(0), "Untitled-4", LanguageId::Rust);
    tabs.register_loaded_document(restored);
    let scratch = Document::new_untitled_named(DocumentId::new(0), "Notes", LanguageId::Rust);
    tabs.register_loaded_document(scratch);
    let next = tabs.new_untitled(LanguageId::PlainText);
    let name = tabs.document(next).map(Document::display_name);
    assert_eq!(name.as_deref(), Some("Untitled-5"));
}

#[cfg(unix)]
#[test]
fn symlinked_file_is_found_by_stored_paths_without_disk_access() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    // `tempdir` lives under `/var` (`/private/var`) on macOS, like `/tmp` and `/private/tmp`.
    let target = dir.path().join("target.rs");
    let link = dir.path().join("link.rs");
    fs::write(&target, "fn main() {}\n")?;
    std::os::unix::fs::symlink(&target, &link)?;
    let canonical = target.canonicalize()?;

    let mut tabs = TabManager::new();
    let OpenOutcome::Opened(id) = tabs.open_file(link.clone())? else {
        return Err("expected Opened for the symlink".into());
    };
    let doc = tabs.document(id).ok_or("missing doc")?;
    assert_eq!(doc.path(), Some(link.as_path()));
    assert_eq!(doc.canonical_path(), Some(canonical.as_path()));

    // Loading the target through its canonical path focuses the symlinked tab.
    let other = Document::from_file(DocumentId::new(0), canonical.clone())?;
    assert_eq!(
        tabs.register_loaded_document(other),
        OpenOutcome::FocusedExisting(id)
    );
    assert_eq!(tabs.documents().len(), 1);

    // Lookups compare stored values: they still work once both files are gone from disk.
    fs::remove_file(&link)?;
    fs::remove_file(&target)?;
    assert_eq!(tabs.document_id_for_path(&link), Some(id));
    assert_eq!(tabs.document_id_for_path(&canonical), Some(id));
    assert_eq!(tabs.open_file(canonical)?, OpenOutcome::FocusedExisting(id));

    // Closing records one entry; re-recording through the other path deduplicates it.
    let closed = tabs.close_by_id(id).ok_or("missing closed doc")?;
    tabs.record_closed_tab(&closed, None);
    tabs.record_closed_tab(&closed, None);
    assert_eq!(tabs.closed_tab_count(), 1);
    Ok(())
}

#[test]
fn rebinding_drops_the_stored_canonical_path() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("a.rs");
    fs::write(&path, "fn a() {}\n")?;
    let mut doc = Document::from_file(DocumentId::new(0), path.clone())?;
    let canonical = path.canonicalize()?;
    assert!(doc.refers_to(&path));
    assert!(doc.refers_to(&canonical));

    let renamed = dir.path().join("b.rs");
    doc.rebind_path(renamed.clone());
    assert_eq!(doc.canonical_path(), None);
    assert!(doc.refers_to(&renamed));
    assert!(!doc.refers_to(&canonical));

    // A canonical path equal to the path is not stored twice.
    doc.set_canonical_path(Some(renamed));
    assert_eq!(doc.canonical_path(), None);
    let resolved = dir.path().join("resolved").join("b.rs");
    doc.set_canonical_path(Some(resolved.clone()));
    assert!(doc.refers_to(&resolved));

    let mut untitled = Document::new_untitled(DocumentId::new(0), 1, LanguageId::Rust);
    untitled.set_canonical_path(Some(resolved.clone()));
    assert!(!untitled.refers_to(&resolved));
    Ok(())
}
