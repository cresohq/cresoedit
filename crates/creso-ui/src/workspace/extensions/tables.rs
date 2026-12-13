//! Whether the Creso Tables extension is installed and enabled.

use creso_extensions::addons::AddonRuntime;

use super::ExtensionSidebar;

impl ExtensionSidebar {
    /// Whether the Creso Tables extension is installed and enabled.
    pub(in crate::workspace) fn tables_installed(&self) -> bool {
        self.addons
            .installed()
            .iter()
            .any(|addon| matches!(addon.runtime, Some(AddonRuntime::Tables)))
    }
}
