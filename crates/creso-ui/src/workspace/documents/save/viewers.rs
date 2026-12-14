//! Saving tabs whose content a viewer owns instead of a text buffer: extension editor tabs.

use std::path::PathBuf;

use creso_core::DocumentId;
use gpui_kit::Context;

use crate::workspace::CresoWorkspace;
use crate::workspace::custom_editor::workspace as custom;

/// Saves `doc_id` in place (`None`) or under a new path when a viewer owns its content.
/// `false` for every other tab, which the text save handles.
pub(super) fn save_viewer(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    save_as: Option<PathBuf>,
    close_after: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(doc) = ws.tabs.document(doc_id) else {
        return false;
    };
    if !doc.is_custom() {
        return false;
    }
    match save_as {
        Some(chosen) => custom::save_as(ws, doc_id, chosen, close_after, cx),
        None => custom::save_in_place(ws, doc_id, close_after, cx),
    }
    true
}
