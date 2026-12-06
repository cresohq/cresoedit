//! The installed paged-document extension that opens PDF tabs.

use creso_extensions::addons::{AddonRuntime, DocumentFormat};
use creso_extensions::paged_api::PagedDocumentTool;

use super::ExtensionSidebar;

impl ExtensionSidebar {
    /// The active extension that opens PDFs, if one is installed and enabled.
    pub(in crate::workspace) fn pdf_tool(&self) -> Option<PagedDocumentTool> {
        self.addons
            .installed()
            .iter()
            .find_map(|addon| match &addon.runtime {
                Some(AddonRuntime::PagedDocument(tool))
                    if addon
                        .manifest
                        .document_formats
                        .contains(&DocumentFormat::Pdf) =>
                {
                    Some(tool.clone())
                }
                _ => None,
            })
    }
}
