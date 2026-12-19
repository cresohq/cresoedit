use std::error::Error;
use std::path::PathBuf;

use creso_core::{Document, DocumentId, OpenOutcome, TabManager};

use super::{DeleteBaseline, TabsAfterDelete, deleted_message, unsaved_under};

/// Opens a saved (clean) tab for `path` holding no text.
fn open(tabs: &mut TabManager, path: &str) -> Result<DocumentId, Box<dyn Error>> {
    match tabs.register_loaded_document(Document::new_at_path(DocumentId::new(0), path.into())) {
        OpenOutcome::Opened(id) => Ok(id),
        OpenOutcome::FocusedExisting(_) => Err(format!("{path} was already open").into()),
    }
}

/// Types `text` into the tab `id`, leaving it unsaved.
fn edit(tabs: &mut TabManager, id: DocumentId, text: &str) -> Result<(), Box<dyn Error>> {
    tabs.document_mut(id)
        .ok_or("tab is gone")?
        .sync_content(text);
    Ok(())
}

fn targets(paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

#[test]
fn unsaved_tabs_under_a_deleted_folder_or_file_need_an_answer() -> Result<(), Box<dyn Error>> {
    let mut tabs = TabManager::new();
    let inside = open(&mut tabs, "/proj/src/lib.rs")?;
    let nested = open(&mut tabs, "/proj/src/deep/mod.rs")?;
    let _clean = open(&mut tabs, "/proj/src/clean.rs")?;
    let sibling = open(&mut tabs, "/proj/srcs/other.rs")?;
    let preview = open(&mut tabs, "/proj/src/README.md")?;
    edit(&mut tabs, inside, "edited")?;
    edit(&mut tabs, nested, "edited")?;
    edit(&mut tabs, sibling, "edited")?;
    edit(&mut tabs, preview, "edited")?;
    let is_preview = |id| id == preview;

    let folder = unsaved_under(&tabs, &targets(&["/proj/src"]), is_preview);
    assert_eq!(folder, vec![inside, nested]);

    let file = unsaved_under(&tabs, &targets(&["/proj/srcs/other.rs"]), is_preview);
    assert_eq!(file, vec![sibling]);
    assert_eq!(
        unsaved_under(&tabs, &targets(&["/proj/lib"]), is_preview),
        Vec::new()
    );
    Ok(())
}

#[test]
fn only_tabs_untouched_since_the_delete_started_close() -> Result<(), Box<dyn Error>> {
    let mut tabs = TabManager::new();
    let untouched = open(&mut tabs, "/proj/src/a.rs")?;
    let discarded = open(&mut tabs, "/proj/src/b.rs")?;
    let typed_meanwhile = open(&mut tabs, "/proj/src/c.rs")?;
    let typed_more = open(&mut tabs, "/proj/src/d.rs")?;
    let outside = open(&mut tabs, "/proj/other.rs")?;
    // Unsaved edits the user chose to discard in the dialog.
    edit(&mut tabs, discarded, "discard me")?;
    edit(&mut tabs, typed_more, "first")?;
    let deleted = targets(&["/proj/src"]);
    let baseline = DeleteBaseline::capture(&tabs, &deleted);

    // Typed while the delete ran on the background executor.
    edit(&mut tabs, typed_meanwhile, "new text")?;
    edit(&mut tabs, typed_more, "first and more")?;
    edit(&mut tabs, outside, "elsewhere")?;
    let opened_meanwhile = open(&mut tabs, "/proj/src/e.rs")?;

    assert_eq!(
        baseline.tabs_after_delete(&tabs, &deleted),
        TabsAfterDelete {
            close: vec![untouched, discarded, opened_meanwhile],
            keep: vec![typed_meanwhile, typed_more],
        }
    );
    Ok(())
}

#[test]
fn a_deleted_file_keeps_its_tab_only_when_edited_meanwhile() -> Result<(), Box<dyn Error>> {
    let mut tabs = TabManager::new();
    let id = open(&mut tabs, "/proj/notes.md")?;
    let deleted = targets(&["/proj/notes.md"]);
    let baseline = DeleteBaseline::capture(&tabs, &deleted);
    let closes = TabsAfterDelete {
        close: vec![id],
        keep: Vec::new(),
    };
    assert_eq!(baseline.tabs_after_delete(&tabs, &deleted), closes);

    edit(&mut tabs, id, "typed")?;
    let kept = baseline.tabs_after_delete(&tabs, &deleted);
    assert_eq!(kept.keep, vec![id]);
    // Typing and then undoing it back to the saved text leaves nothing to keep.
    edit(&mut tabs, id, "")?;
    assert_eq!(baseline.tabs_after_delete(&tabs, &deleted), closes);
    // A partial delete only touches the tabs under entries that were actually removed.
    let none: &[PathBuf] = &[];
    assert_eq!(
        baseline.tabs_after_delete(&tabs, none),
        TabsAfterDelete::default()
    );
    Ok(())
}

#[test]
fn the_status_line_mentions_tabs_kept_open() {
    assert_eq!(deleted_message(1, 0), "Item deleted");
    assert_eq!(deleted_message(3, 0), "Deleted 3 items");
    assert_eq!(
        deleted_message(1, 1),
        "Item deleted. A tab edited meanwhile stays open with its unsaved changes."
    );
    assert_eq!(
        deleted_message(2, 2),
        "Deleted 2 items. 2 tabs edited meanwhile stay open with their unsaved changes."
    );
}
