//! Routing binary files and attaching viewers.

use std::path::{Path, PathBuf};

use creso_core::{CoreError, DecodeError, DocumentId};
use gpui_kit::{Context, Window};

use super::workspace::{Load, default_for, load_tab};
use crate::workspace::{CresoWorkspace, StatusLevel, StatusNotice};

/// Search text that finds the Hex Editor extension in the Extensions sidebar.
const EXTENSION_FILTER: &str = "hex editor";

/// Creates the view of a PDF, video, or custom editor tab. `false` for every other
/// kind of tab.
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
        true
    } else if doc.is_video() {
        ws.attach_video_view(doc_id, focus, window, cx);
        true
    } else if doc.is_custom() {
        super::workspace::attach_view(ws, doc_id, focus, window, cx)
    } else {
        false
    }
}

/// Open a binary file in an extension editor (the default
/// editor for its type, else one that takes any binary file), or the status bar points to the
/// Hex Editor extension. `false` for every other failure.
pub(crate) fn open_binary_file(
    ws: &mut CresoWorkspace,
    path: &Path,
    error: &CoreError,
    load: Load,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) -> bool {
    if !matches!(error, CoreError::Decode(DecodeError::Binary)) || creso_ssh::is_remote(path) {
        return false;
    }
    if crate::workspace::extensions::custom_editors::inventory_pending(ws) {
        // Restored before the extensions loaded: which editor opens it is decided once they have.
        ws.extensions
            .custom_editors
            .awaiting_inventory
            .push((path.to_path_buf(), load));
        return true;
    }
    route_binary(ws, path.to_path_buf(), load, window, cx);
    true
}

/// Opens the binary files that waited for the extension inventory. Runs after every inventory
/// load; does nothing when none waits.
pub(crate) fn open_awaiting_inventory(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    if crate::workspace::extensions::custom_editors::inventory_pending(ws) {
        return;
    }
    for (path, load) in std::mem::take(&mut ws.extensions.custom_editors.awaiting_inventory) {
        route_binary(ws, path, load, window, cx);
    }
}

/// Opens `path` in the default editor for its type, else one that takes any binary file, else
/// shows the hint.
fn route_binary(
    ws: &mut CresoWorkspace,
    path: PathBuf,
    load: Load,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let choice = default_for(ws, &path).or_else(|| ws.extensions.custom_editors.binary_fallback());
    if let Some(choice) = choice {
        load_tab(path, choice, load, window, cx);
    } else {
        show_binary_hint(ws, &path);
    }
}

/// A file that looks binary could not open as text and no extension's editor takes it: says so
/// in the status bar with a link to the Hex Editor extension. Nothing is installed.
fn show_binary_hint(ws: &mut CresoWorkspace, path: &Path) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    ws.status.notice_held_until = None;
    ws.status.notice = Some(StatusNotice {
        level: StatusLevel::BinaryHint,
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
