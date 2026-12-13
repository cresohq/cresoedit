//! Whether the Hex Editor extension is installed and enabled.

use creso_extensions::addons::AddonRuntime;

use super::ExtensionSidebar;

impl ExtensionSidebar {
    /// Whether the Hex Editor extension is installed and enabled.
    pub(in crate::workspace) fn hex_editor_installed(&self) -> bool {
        self.addons
            .installed()
            .iter()
            .any(|addon| matches!(addon.runtime, Some(AddonRuntime::HexEditor)))
    }
}
