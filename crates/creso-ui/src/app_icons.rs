//! The app icons embedded in the binary: one per theme that has one, plus the legacy icon.
//!
//! The list comes from the files in `assets/app-icons/` (rendered by `scripts/app-icons.sh`),
//! so adding a theme's icon needs no code change.

use crate::assets::{APP_ICONS_DIR, PackAssets};
use creso_core::app_icon::{AppIconChoice, DEFAULT_ICON_ID, LEGACY_ICON_ID};
use creso_kit::SharedString;
use std::sync::OnceLock;

const EXTENSION: &str = ".webp";

/// One embedded app icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppIconAsset {
    /// Theme id, or [`LEGACY_ICON_ID`].
    pub id: SharedString,
    /// Asset path for `img`.
    pub path: SharedString,
}

/// Every embedded icon: the default first, then the theme icons by id, the legacy icon last.
pub(crate) fn all() -> &'static [AppIconAsset] {
    static ICONS: OnceLock<Vec<AppIconAsset>> = OnceLock::new();
    ICONS.get_or_init(|| {
        let paths = PackAssets::iter().map(std::borrow::Cow::into_owned);
        catalog(paths)
    })
}

/// The icon to show for `choice` while `theme_id` is active.
pub(crate) fn resolve(choice: &AppIconChoice, theme_id: &str) -> Option<&'static AppIconAsset> {
    let icons = all();
    let find = |id: &str| icons.iter().find(|icon| icon.id == id);
    find(choice.resolve(theme_id, |id| find(id).is_some()))
}

/// Builds the sorted list from embedded asset paths, ignoring everything outside the folder.
fn catalog(paths: impl IntoIterator<Item = String>) -> Vec<AppIconAsset> {
    let mut icons: Vec<AppIconAsset> = paths
        .into_iter()
        .filter_map(|path| {
            let id = path.strip_prefix(APP_ICONS_DIR)?.strip_suffix(EXTENSION)?;
            let id = (!id.is_empty() && !id.contains('/')).then(|| id.to_owned())?;
            Some(AppIconAsset {
                id: id.into(),
                path: path.into(),
            })
        })
        .collect();
    icons.sort_by_key(|icon| (sort_rank(&icon.id), icon.id.clone()));
    icons
}

fn sort_rank(id: &str) -> u8 {
    match id {
        DEFAULT_ICON_ID => 0,
        LEGACY_ICON_ID => 2,
        _ => 1,
    }
}

/// Encoded bytes of the icon at `path`, for the Dock and the Linux launcher.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn bytes(path: &str) -> Option<std::borrow::Cow<'static, [u8]>> {
    PackAssets::get(path).map(|asset| asset.data)
}

#[cfg(test)]
mod tests;
