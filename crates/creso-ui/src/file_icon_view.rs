use creso_core::icon_pack::FolderIconStyle;
use creso_core::{Document, LanguageId};
use creso_projects::FlatTreeRow;
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::{AnyElement, App, IntoElement, Styled, img, rems};
use std::path::Path;
use std::sync::Arc;

use crate::icon_pack_registry::{IconPackRegistry, ResolvedIcon};
use crate::workspace::CresoWorkspace;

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

/// What file and folder icons are drawn with. Cheap to clone, so views that must not read the
/// workspace (the Explorer) can carry their own copy; equal when nothing they draw differs.
#[derive(Clone)]
pub(crate) struct FileIcons {
    packs: Arc<IconPackRegistry>,
    pack: String,
    folder_style: FolderIconStyle,
}

impl PartialEq for FileIcons {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.packs, &other.packs)
            && self.pack == other.pack
            && self.folder_style == other.folder_style
    }
}

impl FileIcons {
    pub(crate) fn file(
        &self,
        path: Option<&Path>,
        language: LanguageId,
        size: f32,
        cx: &App,
    ) -> AnyElement {
        file_icon(&self.packs, &self.pack, path, language, size, cx)
    }

    /// The icon of an Explorer row.
    pub(crate) fn tree(&self, row: &FlatTreeRow, cx: &App) -> AnyElement {
        if !row.is_dir {
            return self.file(Some(&row.path), row.language, 15., cx);
        }
        folder_icon(
            &self.packs,
            &self.pack,
            self.folder_style,
            &row.path,
            row.is_expanded,
            15.,
            cx,
        )
    }
}

fn file_icon(
    packs: &IconPackRegistry,
    pack: &str,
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
    packs
        .resolve(pack, IconName::File, |p| {
            p.resolve_file(name, key, !cx.theme().is_dark())
        })
        .render(size)
}

fn folder_icon(
    packs: &IconPackRegistry,
    pack: &str,
    folder_style: FolderIconStyle,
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
    packs
        .resolve(pack, minimal, |p| {
            p.resolve_folder(
                path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default(),
                expanded,
                folder_style,
                !cx.theme().is_dark(),
            )
        })
        .render(size)
}

impl CresoWorkspace {
    /// The icons as this workspace draws them, for views that do not read the workspace.
    pub(crate) fn file_icons(&self) -> FileIcons {
        FileIcons {
            packs: self.icon_packs.clone(),
            pack: self.config.icon_pack.clone(),
            folder_style: self.config.folder_icon_style,
        }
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

    pub(crate) fn folder_icon(
        &self,
        path: &Path,
        expanded: bool,
        size: f32,
        cx: &App,
    ) -> AnyElement {
        folder_icon(
            &self.icon_packs,
            &self.config.icon_pack,
            self.config.folder_icon_style,
            path,
            expanded,
            size,
            cx,
        )
    }
}
