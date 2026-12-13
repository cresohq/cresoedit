//! Whether the GitHub Stars extension is installed and enabled.

use creso_extensions::addons::AddonRuntime;
use gpui_kit::{Context, Window};

use super::ExtensionSidebar;
use crate::workspace::CresoWorkspace;

/// Turns the built-in features of the PDF Viewer, Creso Tables, and GitHub Stars extensions on
/// or off after the installed extensions changed.
pub(super) fn sync_built_in_features(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.sync_pdf_tool(cx);
    crate::workspace::table_view::sync_extension(ws, window, cx);
    crate::workspace::github_stars::sync(ws, cx);
}

impl ExtensionSidebar {
    /// Whether the GitHub Stars extension is installed and enabled.
    pub(in crate::workspace) fn github_stars_installed(&self) -> bool {
        self.addons
            .installed()
            .iter()
            .any(|addon| matches!(addon.runtime, Some(AddonRuntime::GithubStars)))
    }
}
