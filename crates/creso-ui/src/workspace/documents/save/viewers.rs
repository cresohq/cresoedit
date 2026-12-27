//! Saving tabs whose content a viewer owns instead of a text buffer: extension editor tabs, and
//! Save As for raster images, videos, and built-in PDF tabs, which copies the file.

use std::path::PathBuf;

use creso_core::{DocumentId, FileCopy, ReadOnlyPolicy, copy_file_contents};
use gpui_kit::Context;
use tracing::{error, info};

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

/// Save As for a tab without a text buffer (raster image, video, PDF without an extension): copies the file's bytes
/// unchanged to `target` on the background executor, so the empty placeholder text is never
/// written. Choosing the file itself leaves it untouched. The tab stays on the original file.
/// A read-only target is refused with an error. `false` for tabs with text or an extension
/// editor.
pub(super) fn copy_viewer_file(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    target: PathBuf,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(doc) = ws.tabs.document(doc_id) else {
        return false;
    };
    if doc.is_custom() || !doc.is_viewer_only() {
        return false;
    }
    let Some(source) = doc.path().map(PathBuf::from) else {
        return true;
    };
    if let Some(error) = ws.worktree_save_block(doc, &target, cx) {
        ws.set_error(error);
        cx.notify();
        return true;
    }
    cx.spawn(async move |this, cx| {
        let target_for_io = target.clone();
        let result = cx
            .background_executor()
            .spawn(
                async move { copy_file_contents(&source, &target_for_io, ReadOnlyPolicy::Refuse) },
            )
            .await;
        let name = target.file_name().map_or_else(
            || target.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let _ = this.update(cx, |ws, cx| {
            match result {
                Ok(FileCopy::Copied) => {
                    info!(path = %target.display(), "Saved a copy of a viewer file");
                    ws.set_format_info(tr!("workspace.viewers.saved_a_copy", name));
                }
                Ok(FileCopy::SameFile) => ws.set_format_info(tr!("workspace.shared.saved", name)),
                Err(err) => {
                    error!(path = %target.display(), ?err, "Copying a viewer file failed");
                    ws.set_error(tr!("workspace.shared.save_failed", err));
                }
            }
            cx.notify();
        });
    })
    .detach();
    true
}
