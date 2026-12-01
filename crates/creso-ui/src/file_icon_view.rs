use creso_core::{Document, LanguageId};
use creso_projects::FlatTreeRow;
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::{AnyElement, App, IntoElement, Styled, img, rems};
use std::path::Path;

use crate::{icon_pack_registry::ResolvedIcon, workspace::CresoWorkspace};

impl ResolvedIcon {
    fn render(self, size: f32) -> AnyElement {
        let size = rems(size / 16.0);
        match self {
            Self::Embedded(path) => img(path).size(size).flex_shrink_0().into_any_element(),
            Self::FilePath(path) => img(path).size(size).flex_shrink_0().into_any_element(),
            Self::MinimalLucide(icon) => Icon::new(icon).size(size).into_any_element(),
        }
    }
}

impl CresoWorkspace {
    pub(crate) fn file_icon(
        &self,
        path: Option<&Path>,
        language: LanguageId,
        size: f32,
        cx: &App,
    ) -> AnyElement {
        let name = path
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let key = match language {
            LanguageId::Jsx => "jsx",
            LanguageId::Xliff => "xliff",
            _ => language.syntax_key(),
        };
        self.icon_packs
            .resolve(&self.config.icon_pack, IconName::File, |p| {
                p.resolve_file(name, key, !cx.theme().is_dark())
            })
            .render(size)
    }

    pub(crate) fn document_icon(&self, doc: &Document, size: f32, cx: &App) -> AnyElement {
        self.file_icon(doc.path(), doc.language(), size, cx)
    }

    pub(crate) fn folder_icon(
        &self,
        path: &Path,
        expanded: bool,
        size: f32,
        cx: &App,
    ) -> AnyElement {
        let minimal = if expanded {
            IconName::FolderOpen
        } else {
            IconName::Folder
        };
        self.icon_packs
            .resolve(&self.config.icon_pack, minimal, |p| {
                p.resolve_folder(
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default(),
                    expanded,
                    self.config.folder_icon_style,
                    !cx.theme().is_dark(),
                )
            })
            .render(size)
    }

    pub(crate) fn tree_icon(&self, row: &FlatTreeRow, cx: &App) -> AnyElement {
        if !row.is_dir {
            return self.file_icon(Some(&row.path), row.language, 15., cx);
        }
        self.folder_icon(&row.path, row.is_expanded, 15., cx)
    }
}
