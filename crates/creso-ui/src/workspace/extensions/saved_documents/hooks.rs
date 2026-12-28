//! Hooks for the headless scenario `extension_documents`.

use creso_core::DocumentId;
use creso_kit::{App, Context, Window};

use crate::workspace::CresoWorkspace;

/// Reads the installed extensions again.
pub(crate) fn reload(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.reload_extensions(window, cx);
}

/// Opens the panel of `extension_id`, like a click on its button.
pub(crate) fn open_panel(
    ws: &mut CresoWorkspace,
    extension_id: &str,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.select_extension_id(extension_id, window, cx);
}

/// Clicks `item_id` in the open panel.
pub(crate) fn open_item(
    ws: &mut CresoWorkspace,
    item_id: &str,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.open_extension_item(item_id, window, cx);
}

pub(crate) fn save(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.save_document(doc_id, false, window, cx);
}

/// Closes the tab without asking, like Discard in the dialog.
pub(crate) fn discard(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.force_close_tab(doc_id, window, cx);
}

/// Opens the Markdown preview of the document in the focused pane.
pub(crate) fn open_preview(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(action) = ws.markdown_preview_action(ws.layout.focused_pane(), doc_id) {
        ws.on_open_markdown_preview(&action, window, cx);
    }
}

pub(crate) fn previewed_text(ws: &CresoWorkspace, doc_id: DocumentId, cx: &App) -> Option<String> {
    ws.previewed_text(doc_id, cx)
}

pub(crate) fn revision(ws: &CresoWorkspace, doc_id: DocumentId) -> Option<&str> {
    let tab = ws.extensions.documents.get(&doc_id)?;
    Some(&tab.revision)
}

pub(crate) fn notice(ws: &CresoWorkspace) -> Option<&str> {
    let notice = ws.status.notice.as_ref()?;
    Some(&notice.message)
}
