//! Compose CresoEdit's full-color image bundle with GPUI's control icons.
use creso_kit::{AssetSource, Result, SharedString, assets::Assets};
use rust_embed::RustEmbed;
use std::borrow::Cow;

/// Folder of the embedded app icons, see [`crate::app_icons`].
pub(crate) const APP_ICONS_DIR: &str = "app-icons/";

#[derive(RustEmbed)]
#[folder = "assets"]
pub(crate) struct PackAssets;

creso_kit::assets::icon_assets!(
    MinimalAssets,
    [
        Bookmark,
        Brain,
        Bug,
        CalendarClock,
        Circle,
        ClipboardPaste,
        Clock,
        File,
        FileCode,
        FilePlus,
        Folder,
        FolderOpen,
        Flag,
        FolderPlus,
        GitPullRequest,
        KeyRound,
        Lightbulb,
        ListClock,
        ListCollapse,
        ListTodo,
        MessageSquare,
        NotebookPen,
        Package,
        Pause,
        Pencil,
        Play,
        Plug,
        Puzzle,
        Regex,
        SlidersHorizontal,
        Sparkles,
        Terminal,
        Trash,
        Volume2,
        VolumeX,
        WandSparkles,
        WholeWord,
        Workflow,
        X,
        Zap,
    ]
);

pub(crate) struct CresoAssets;

impl AssetSource for CresoAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.starts_with(APP_ICONS_DIR)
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
