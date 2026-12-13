//! The workspace side of workbook tabs: their views, opening workbook files while the Creso
//! Tables extension is on, saving, events, and reloads.

use std::path::{Path, PathBuf};

use creso_core::{Document, DocumentId};
use creso_workbook::SaveTarget;
use gpui_kit::{
    AnyElement, App, Context, Focusable as _, IntoElement as _, StyleRefinement, Styled as _,
    Window,
};

use super::{WorkbookView, WorkbookViewEvent};
use crate::workspace::CresoWorkspace;

/// Creates the workbook tab's view (nothing is read until it is drawn). `false` for other tabs.
pub(crate) fn attach_view(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    focus: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(doc) = ws.tabs.document(doc_id).filter(|doc| doc.is_workbook()) else {
        return false;
    };
    let Some(path) = doc.path().map(PathBuf::from) else {
        return true;
    };
    let view = ws.extensions.workbooks.ensure(doc_id, path, window, cx);
    if focus {
        let handle = view.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }
    true
}

/// The workbook tab's own view, reused between frames unless it changed.
pub(crate) fn render_document(ws: &CresoWorkspace, doc_id: DocumentId) -> AnyElement {
    ws.extensions.workbooks.view(doc_id).map_or_else(
        || gpui_kit::div().into_any_element(),
        |view| {
            view.clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element()
        },
    )
}

/// Saves a workbook tab in place or to another file.
pub(crate) fn save(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    target: SaveTarget,
    close_after: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(view) = ws.extensions.workbooks.view(doc_id) {
        view.update(cx, |view, cx| view.save(target, close_after, cx));
    }
}

/// Save As target for a workbook: the name the dialog confirmed, or with the workbook's own
/// extension added (so Excel opens the copy), which never replaces an existing file.
pub(crate) fn save_as_target(chosen: PathBuf, path: &Path) -> SaveTarget {
    let macros = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsm"));
    let wanted = if macros { "xlsm" } else { "xlsx" };
    let matches = chosen
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted));
    if matches {
        return SaveTarget::SaveAs {
            path: chosen,
            overwrite: true,
        };
    }
    let mut name = chosen.into_os_string();
    name.push(".");
    name.push(wanted);
    SaveTarget::SaveAs {
        path: PathBuf::from(name),
        overwrite: false,
    }
}

/// The file of a workbook tab changed on disk: a tab without edits reads it again, a tab
/// with edits keeps them and says so.
pub(crate) fn reload_from_disk(ws: &CresoWorkspace, doc_id: DocumentId, cx: &mut App) {
    if let Some(view) = ws.extensions.workbooks.view(doc_id) {
        view.update(cx, WorkbookView::reload_from_disk);
    }
}

/// Undo or redo from the Edit menu on a workbook tab. `false` for other tabs.
pub(crate) fn undo_in_grid(
    ws: &CresoWorkspace,
    redo: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(view) = ws
        .active_focused_doc_id()
        .and_then(|doc_id| ws.extensions.workbooks.view(doc_id))
    else {
        return false;
    };
    view.update(cx, |view, cx| view.undo(redo, window, cx));
    true
}

pub(super) fn on_event(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    event: WorkbookViewEvent,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    match event {
        WorkbookViewEvent::DirtyChanged(dirty) => {
            if let Some(doc) = ws.tabs.document_mut(doc_id) {
                doc.set_viewer_dirty(dirty);
            }
            if dirty {
                ws.pin_edited_preview(doc_id, cx);
            }
            ws.update_window_title(window, cx);
            cx.notify();
        }
        WorkbookViewEvent::Saved {
            path,
            stamp,
            close_after,
        } => ws.finish_viewer_save(doc_id, &path, stamp, close_after, window, cx),
        WorkbookViewEvent::SaveFailed(message) => {
            ws.modal.pending_close = None;
            ws.set_error(format!("Save failed: {message}"));
            cx.notify();
        }
        WorkbookViewEvent::RequestSaveAs => ws.prompt_save_as(doc_id, false, window, cx),
    }
}

/// A workbook file that could not open as text opens as a workbook tab while the Creso
/// Tables extension is on. `false` for every other file (the hex fallback then runs).
pub(crate) fn open_workbook_file(
    ws: &CresoWorkspace,
    path: &Path,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) -> bool {
    if !creso_core::FileKind::is_workbook_path(path)
        || creso_ssh::is_remote(path)
        || !super::super::tables_enabled(ws)
    {
        return false;
    }
    let path = path.to_path_buf();
    cx.spawn_in(window, async move |this, cx| {
        let loaded = cx
            .background_executor()
            .spawn(async move { Document::from_workbook_file(DocumentId::new(0), path) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            match loaded {
                Ok(doc) => {
                    ws.register_doc_in_focused_pane(doc, true, false, window, cx);
                    ws.update_window_title(window, cx);
                }
                Err(error) => ws.set_error(format!("Could not open the workbook: {error}")),
            }
            cx.notify();
        });
    })
    .detach();
    true
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use creso_workbook::SaveTarget;

    use super::save_as_target;

    #[test]
    fn save_as_keeps_the_workbook_extension() {
        let book = Path::new("/tmp/book.xlsx");
        assert_eq!(
            save_as_target(PathBuf::from("/tmp/copy.XLSX"), book),
            SaveTarget::SaveAs {
                path: PathBuf::from("/tmp/copy.XLSX"),
                overwrite: true
            }
        );
        assert_eq!(
            save_as_target(PathBuf::from("/tmp/copy"), book),
            SaveTarget::SaveAs {
                path: PathBuf::from("/tmp/copy.xlsx"),
                overwrite: false
            }
        );
        assert_eq!(
            save_as_target(
                PathBuf::from("/tmp/copy.xlsx"),
                Path::new("/tmp/macros.xlsm")
            ),
            SaveTarget::SaveAs {
                path: PathBuf::from("/tmp/copy.xlsx.xlsm"),
                overwrite: false
            }
        );
    }
}
