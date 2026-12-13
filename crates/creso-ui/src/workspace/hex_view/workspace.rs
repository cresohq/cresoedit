//! The workspace side of hex tabs: their views, saving, events, Open as Hex, and the hint for
//! binary files while the Hex Editor extension is off.

use std::path::{Path, PathBuf};

use creso_core::hex::HexSaveTarget;
use creso_core::{CoreError, DecodeError, Document, DocumentId};
use gpui_kit::{
    AnyElement, App, Context, Focusable as _, IntoElement as _, StyleRefinement, Styled as _,
    Window,
};

use super::{HexView, HexViewEvent};
use crate::actions::OpenAsHex;
use crate::workspace::{CresoWorkspace, StatusLevel, StatusNotice};

/// Search text that finds the extension in the Extensions sidebar.
const EXTENSION_FILTER: &str = "hex editor";

/// Whether a file that looks binary may open as a hex tab: the extension is on, or the
/// inventory has not loaded yet (the tab then waits for it).
fn tabs_allowed(ws: &CresoWorkspace) -> bool {
    ws.extensions.hex.enabled() != Some(false)
}

/// Whether opening `path` may turn straight into a hex tab when it looks binary. A workbook
/// goes through [`open_binary_file`] instead while Creso Tables is on, so it opens as a grid.
pub(crate) fn tabs_allowed_for(ws: &CresoWorkspace, path: &Path) -> bool {
    hex_fallback(
        tabs_allowed(ws),
        crate::workspace::table_view::tables_enabled(ws),
        path,
    )
}

fn hex_fallback(hex_tabs: bool, tables: bool, path: &Path) -> bool {
    hex_tabs && !(tables && creso_core::FileKind::is_workbook_path(path))
}

/// Whether the Hex Editor extension is installed and enabled.
pub(crate) fn editor_enabled(ws: &CresoWorkspace) -> bool {
    ws.extensions.hex.enabled() == Some(true)
}

/// Hands the extension's state to every hex tab (after the inventory loaded or changed).
pub(crate) fn sync_extension(ws: &mut CresoWorkspace, cx: &mut App) {
    let enabled = ws.extensions.hex_editor_installed();
    ws.extensions.hex.set_enabled(enabled, cx);
}

/// Creates the view of a PDF, video, or hex tab. `false` for every other kind of tab.
pub(crate) fn attach_viewer_tab(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    focus: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(doc) = ws.tabs.document(doc_id) else {
        return false;
    };
    if doc.is_pdf() {
        ws.attach_pdf_view(doc_id, focus, window, cx);
    } else if doc.is_video() {
        ws.attach_video_view(doc_id, focus, window, cx);
    } else if doc.is_hex() {
        attach_view(ws, doc_id, focus, window, cx);
    } else if doc.is_custom() {
        return crate::workspace::custom_editor::workspace::attach_view(
            ws, doc_id, focus, window, cx,
        );
    } else {
        return crate::workspace::table_view::workbook::attach_view(ws, doc_id, focus, window, cx);
    }
    true
}

/// Creates the hex tab's view (nothing is read until it is drawn).
fn attach_view(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    focus: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(path) = ws
        .tabs
        .document(doc_id)
        .and_then(|doc| doc.path().map(PathBuf::from))
    else {
        return;
    };
    let view = ws.extensions.hex.ensure(doc_id, path, window, cx);
    if focus {
        let handle = view.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }
}

/// The hex tab's own view, reused between frames unless it changed.
pub(crate) fn render_document(ws: &CresoWorkspace, doc_id: DocumentId) -> AnyElement {
    ws.extensions.hex.view(doc_id).map_or_else(
        || gpui_kit::div().into_any_element(),
        |view| {
            view.clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element()
        },
    )
}

/// Saves a hex tab in place or as a copy.
pub(crate) fn save(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    target: HexSaveTarget,
    close_after: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(view) = ws.extensions.hex.view(doc_id) {
        view.update(cx, |view, cx| view.save(target, close_after, cx));
    }
}

/// The file of a hex tab changed on disk: a clean tab reads it again, a tab with edits
/// keeps them and says so.
pub(crate) fn reload_from_disk(ws: &CresoWorkspace, doc_id: DocumentId, cx: &mut App) {
    if let Some(view) = ws.extensions.hex.view(doc_id) {
        view.update(cx, HexView::reload_from_disk);
    }
}

pub(crate) fn on_event(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    event: HexViewEvent,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    match event {
        HexViewEvent::DirtyChanged(dirty) => {
            if let Some(doc) = ws.tabs.document_mut(doc_id) {
                doc.set_viewer_dirty(dirty);
            }
            if dirty {
                ws.pin_edited_preview(doc_id, cx);
            }
            ws.update_window_title(window, cx);
            cx.notify();
        }
        HexViewEvent::Saved {
            path,
            stamp,
            close_after,
        } => ws.finish_viewer_save(doc_id, &path, stamp, close_after, window, cx),
        HexViewEvent::SaveFailed(message) => {
            ws.set_error(format!("Save failed: {message}"));
            cx.notify();
        }
        HexViewEvent::OpenExtensions => {
            ws.open_filtered_extensions(EXTENSION_FILTER, window, cx);
        }
        HexViewEvent::RequestSaveAs => ws.prompt_save_as(doc_id, false, window, cx),
    }
}

/// A file that looks binary could not open as text, and the Hex Editor extension is off:
/// says so in the status bar with a link to the extension. Nothing is installed.
pub(crate) fn show_binary_hint(ws: &mut CresoWorkspace, path: &Path) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    ws.status.notice_held_until = None;
    ws.status.notice = Some(StatusNotice {
        level: StatusLevel::HexHint,
        message: format!("“{name}” looks binary and cannot open as text."),
    });
}

/// Hides the status bar notice (the binary file hint's Dismiss).
pub(crate) fn dismiss_notice(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    ws.status.notice_held_until = None;
    if ws.status.notice.take().is_some() {
        cx.notify();
    }
}

/// Opens the Extensions sidebar at the Hex Editor extension.
pub(crate) fn show_extension(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.status.notice_held_until = None;
    ws.status.notice = None;
    ws.open_filtered_extensions(EXTENSION_FILTER, window, cx);
}

/// Opens `path` in a hex tab. A text tab of the file is replaced when it has no unsaved
/// edits; with edits it stays and nothing opens.
pub(crate) fn open_as_hex(
    ws: &mut CresoWorkspace,
    path: PathBuf,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if !editor_enabled(ws) {
        show_binary_hint(ws, &path);
        cx.notify();
        return;
    }
    if creso_ssh::is_remote(&path) {
        ws.set_error("Files on SSH hosts cannot be opened as hex yet.");
        cx.notify();
        return;
    }
    if let Some(open) = ws.tabs.document_id_for_path(&path) {
        ws.sync_editor_to_document(open, cx);
        let Some(doc) = ws.tabs.document(open) else {
            return;
        };
        if doc.is_hex() {
            ws.preview_file(path, true, None, window, cx);
            return;
        }
        if doc.is_dirty() {
            let name = doc.display_name();
            ws.set_error(format!(
                "Save or revert the changes in “{name}” before opening it as hex."
            ));
            cx.notify();
            return;
        }
        ws.force_close_tab(open, window, cx);
    }
    load_tab(path, window, cx);
}

/// A file failed to open because it looks binary: a workbook opens as a workbook tab while
/// Creso Tables is on; otherwise it opens as a hex tab when the extension allows it, or the
/// status bar points to the extension. `false` for every other failure.
pub(crate) fn open_binary_file(
    ws: &mut CresoWorkspace,
    path: &Path,
    error: &CoreError,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) -> bool {
    if !matches!(error, CoreError::Decode(DecodeError::Binary)) || creso_ssh::is_remote(path) {
        return false;
    }
    if crate::workspace::table_view::workbook::open_workbook_file(ws, path, window, cx) {
        return true;
    }
    let custom = crate::workspace::custom_editor::workspace::default_for(ws, path)
        .or_else(|| ws.extensions.custom_editors.binary_fallback());
    if let Some(choice) = custom {
        let load = crate::workspace::custom_editor::workspace::Load {
            as_preview: true,
            ..crate::workspace::custom_editor::workspace::Load::OPEN
        };
        crate::workspace::custom_editor::workspace::load_tab(
            ws,
            path.to_path_buf(),
            choice,
            load,
            window,
            cx,
        );
        return true;
    }
    if tabs_allowed(ws) {
        load_tab(path.to_path_buf(), window, cx);
    } else {
        show_binary_hint(ws, path);
    }
    true
}

/// Opens `path` as a new hex tab of the focused pane (only its size is read here).
fn load_tab(path: PathBuf, window: &Window, cx: &Context<'_, CresoWorkspace>) {
    cx.spawn_in(window, async move |this, cx| {
        let loaded = cx
            .background_executor()
            .spawn(async move { Document::from_hex_file(DocumentId::new(0), path) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            match loaded {
                Ok(doc) => {
                    ws.register_doc_in_focused_pane(doc, true, false, window, cx);
                    ws.update_window_title(window, cx);
                }
                Err(error) => ws.set_error(format!("Could not open as hex: {error}")),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Open as Hex from an Explorer or tab context menu: the file the menu was opened on.
pub(crate) fn on_open_as_hex(
    ws: &mut CresoWorkspace,
    _: &OpenAsHex,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let path = ws.context_menu_path();
    open_file(ws, path, window, cx);
}

/// Open as Hex from the command palette: the active tab's file.
pub(crate) fn open_active_file(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let path = ws
        .active_focused_doc_id()
        .and_then(|doc_id| ws.tabs.document(doc_id)?.path().map(PathBuf::from));
    open_file(ws, path, window, cx);
}

fn open_file(
    ws: &mut CresoWorkspace,
    path: Option<PathBuf>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(path) = path {
        open_as_hex(ws, path, window, cx);
    } else {
        ws.set_error("Open as Hex needs a file saved on disk.");
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::hex_fallback;

    #[test]
    fn workbooks_skip_the_hex_fallback_while_tables_is_on() {
        let book = Path::new("/tmp/book.XLSX");
        let blob = Path::new("/tmp/data.bin");
        assert!(!hex_fallback(true, true, book));
        assert!(hex_fallback(true, false, book));
        assert!(hex_fallback(true, true, blob));
        assert!(!hex_fallback(false, false, blob));
    }
}
