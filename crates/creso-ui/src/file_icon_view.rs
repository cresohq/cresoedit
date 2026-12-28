use std::path::Path;

use creso_core::{Document, LanguageId};
use creso_kit::{AnyElement, App};

pub(crate) use creso_ui_shared::file_icon_view::FileIcons;
use creso_ui_shared::file_icon_view::file_icon;

use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    /// The icons as this workspace draws them, for views that do not read the workspace.
    pub(crate) fn file_icons(&self) -> FileIcons {
        FileIcons::new(
            self.icon_packs.clone(),
            self.config.icon_pack.clone(),
            self.config.folder_icon_style,
        )
    }

    pub(crate) fn file_icon(
        &self,
        path: Option<&Path>,
        language: LanguageId,
        size: f32,
        cx: &App,
    ) -> AnyElement {
        file_icon(
            &self.icon_packs,
            &self.config.icon_pack,
            path,
            language,
            size,
            cx,
        )
    }

    pub(crate) fn document_icon(&self, doc: &Document, size: f32, cx: &App) -> AnyElement {
        self.file_icon(doc.path(), doc.language(), size, cx)
    }
}
