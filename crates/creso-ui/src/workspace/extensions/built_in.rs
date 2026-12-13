//! Features still built into the editor that an installed extension turns on.

use gpui_kit::{Context, Window};

use crate::workspace::CresoWorkspace;

/// Turns the built-in features of the PDF Viewer and Creso Tables extensions on or off after
/// the installed extensions changed.
pub(super) fn sync_built_in_features(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.sync_pdf_tool(cx);
    crate::workspace::table_view::sync_extension(ws, window, cx);
}
