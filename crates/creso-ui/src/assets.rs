//! Compose CresoEdit's full-color image bundle with GPUI's control icons.
use gpui_kit::{AssetSource, Result, SharedString, assets::Assets};
use rust_embed::RustEmbed;
use std::borrow::Cow;

pub(crate) const APP_ICON_PATH: &str = "CresoEdit-rounded-xl.png";

#[derive(RustEmbed)]
#[folder = "assets"]
struct PackAssets;

gpui_kit::assets::icon_assets!(
    MinimalAssets,
    [
        Clock,
        File,
        FilePlus,
        Folder,
        FolderOpen,
        FolderPlus,
        KeyRound,
        ListCollapse,
        NotebookPen,
        Package,
        Pencil,
        Puzzle,
        Trash,
        Volume2,
        X,
    ]
);

pub(crate) struct CresoAssets;

impl AssetSource for CresoAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == APP_ICON_PATH
            || path.starts_with("icon-packs/")
            || path.starts_with("sidebar/")
            || path.starts_with("agents/")
        {
            return Ok(PackAssets::get(path).map(|asset| asset.data));
        }
        if let Some(icon) = MinimalAssets.load(path)? {
            return Ok(Some(icon));
        }
        Assets.load(path)
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(MinimalAssets.list(path)?);
        paths.extend(
            PackAssets::iter()
                .filter(|name| name.starts_with(path))
                .map(Into::into),
        );
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests;
