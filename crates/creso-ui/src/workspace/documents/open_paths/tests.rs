use std::path::PathBuf;

use creso_core::{CoreError, Document, DocumentId, LanguageId, RestoredDocument};

use super::{merge_restored, restored_message};

fn file(path: &str, text: &str) -> (PathBuf, Result<Document, CoreError>) {
    let mut doc = Document::new_at_path(DocumentId::new(0), PathBuf::from(path));
    doc.sync_content(text);
    let saved = doc.text_snapshot();
    let line_ending = doc.line_ending();
    doc.mark_saved_snapshot(saved, line_ending, doc.encoding());
    (PathBuf::from(path), Ok(doc))
}

fn restored(path: Option<&str>, text: &str, changed_on_disk: bool) -> RestoredDocument {
    let mut document = path.map_or_else(
        || Document::new_untitled_named(DocumentId::new(0), "Untitled-2", LanguageId::Rust),
        |path| Document::new_at_path(DocumentId::new(0), PathBuf::from(path)),
    );
    document.sync_content(text);
    RestoredDocument {
        document,
        changed_on_disk,
    }
}

#[test]
fn backups_replace_files_in_place_and_open_the_rest_after_them() {
    let loaded = vec![file("/p/a.rs", "a"), file("/p/b.rs", "b")];
    let backups = vec![
        restored(None, "draft", false),
        restored(Some("/p/b.rs"), "b edited", true),
        restored(Some("/p/c.rs"), "c edited", false),
    ];
    let items = merge_restored(loaded, backups);
    let summary: Vec<_> = items
        .iter()
        .map(|item| {
            let text = item.result.as_ref().map_or_default(Document::text);
            (item.path.clone(), text, item.restored)
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (Some(PathBuf::from("/p/a.rs")), String::from("a"), None),
            (
                Some(PathBuf::from("/p/b.rs")),
                String::from("b edited"),
                Some(true)
            ),
            (None, String::from("draft"), Some(false)),
            (
                Some(PathBuf::from("/p/c.rs")),
                String::from("c edited"),
                Some(false)
            ),
        ]
    );
}

#[test]
fn backups_equal_to_their_file_do_not_open_new_tabs() {
    let items = merge_restored(Vec::new(), vec![restored(Some("/p/a.rs"), "", false)]);
    assert!(items.is_empty());
}

#[test]
fn restore_message_counts_tabs_and_changed_files() {
    assert_eq!(restored_message(0, 0), None);
    assert_eq!(
        restored_message(1, 0).as_deref(),
        Some("Restored 1 unsaved tab.")
    );
    assert_eq!(
        restored_message(3, 2).as_deref(),
        Some("Restored 3 unsaved tabs. 2 files changed on disk: use Save As to keep your edits.")
    );
}
