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
mod tests {
    use gpui_kit::AssetSource;

    use super::CresoAssets;

    #[test]
    fn sidebar_cursor_icons_are_embedded() -> gpui_kit::Result<()> {
        for path in [
            "sidebar/files.svg",
            "sidebar/search.svg",
            "sidebar/folder.svg",
            "sidebar/source-control.svg",
            "icons/file-plus.svg",
            "icons/folder-plus.svg",
            "icons/list-collapse.svg",
        ] {
            assert!(
                CresoAssets.load(path)?.is_some_and(|data| !data.is_empty()),
                "missing sidebar icon asset: {path}"
            );
        }
        Ok(())
    }

    #[test]
    fn agent_provider_icons_are_embedded() -> gpui_kit::Result<()> {
        for provider in creso_agents::ALL_PROVIDERS {
            let path = format!("agents/{}.png", provider.as_str());
            assert!(
                CresoAssets
                    .load(&path)?
                    .is_some_and(|data| data.starts_with(b"\x89PNG\r\n\x1a\n")),
                "missing PNG icon for {provider}"
            );
        }
        Ok(())
    }

    #[test]
    fn additional_control_icons_are_embedded() -> gpui_kit::Result<()> {
        use gpui_kit::assets::IconName;

        for icon in [
            IconName::KeyRound,
            IconName::ListCollapse,
            IconName::NotebookPen,
            IconName::Package,
            IconName::Pencil,
            IconName::Puzzle,
            IconName::Trash,
            IconName::Volume2,
            IconName::X,
        ] {
            let path = icon.path();
            assert!(
                CresoAssets
                    .load(path.as_ref())?
                    .is_some_and(|data| !data.is_empty()),
                "missing control icon asset: {path}"
            );
        }
        Ok(())
    }
}
