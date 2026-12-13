//! Saving tabs whose content a viewer owns instead of a text buffer: PDF, hex, workbook, and
//! extension editor tabs.

use std::path::PathBuf;

use creso_core::DocumentId;
use creso_core::hex::HexSaveTarget;
use creso_extensions::paged_api::SaveTarget;
use creso_workbook::SaveTarget as WorkbookSaveTarget;
use gpui_kit::Context;

use super::targets::pdf_save_as_target;
use crate::workspace::custom_editor::workspace as custom;
use crate::workspace::table_view::workbook;
use crate::workspace::{CresoWorkspace, hex_view};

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
    let (pdf, hex, custom, workbook) = (
        doc.is_pdf(),
        doc.is_hex(),
        doc.is_custom(),
        doc.is_workbook(),
    );
    let path = doc.path().map(PathBuf::from);
    if pdf {
        let target = save_as.map_or(SaveTarget::InPlace, pdf_save_as_target);
        ws.save_pdf(doc_id, target, close_after, cx);
    } else if hex {
        let target = save_as.map_or(
            HexSaveTarget::InPlace { overwrite: false },
            HexSaveTarget::SaveAs,
        );
        hex_view::save(ws, doc_id, target, close_after, cx);
    } else if custom {
        match save_as {
            Some(chosen) => custom::save_as(ws, doc_id, chosen, close_after, cx),
            None => custom::save_in_place(ws, doc_id, close_after, cx),
        }
    } else if workbook {
        let target = match (save_as, path) {
            (None, _) => WorkbookSaveTarget::InPlace { overwrite: false },
            (Some(chosen), Some(path)) => workbook::save_as_target(chosen, &path),
            (Some(_), None) => return false,
        };
        workbook::save(ws, doc_id, target, close_after, cx);
    } else {
        return false;
    }
    true
}
