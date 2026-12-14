//! Inventory access for language tools (`crate::language_tools`).

use std::sync::Arc;

use creso_extensions::addons::{AddonRuntime, NativeExtension};

impl super::ExtensionSidebar {
    /// Enabled extensions that declare language tools: id, display name and runtime.
    pub(crate) fn language_tool_extensions(&self) -> Vec<(String, String, Arc<NativeExtension>)> {
        self.addons
            .installed()
            .iter()
            .filter(|addon| addon.enabled)
            .filter_map(|addon| match &addon.runtime {
                Some(AddonRuntime::Extension(runtime)) if !runtime.language_tools().is_empty() => {
                    Some((
                        addon.manifest.id.clone(),
                        addon.manifest.name.clone(),
                        Arc::clone(runtime),
                    ))
                }
                _ => None,
            })
            .collect()
    }
}
