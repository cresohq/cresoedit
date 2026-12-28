//! Color themes from extension packages (`kind = "theme"`).
//!
//! The picker and the active theme read them from the [`ThemeCatalog`]. Nothing is read from
//! disk unless an enabled theme package is installed, and then only when the list of enabled
//! packages (or one of their versions) changed since the last read.

use creso_extensions::addons::{AddonKind, AddonStore, Inventory, ThemeSource};
use creso_kit::App;
use std::sync::atomic::{AtomicBool, Ordering};

use tracing::warn;

use super::{CustomThemeSet, ThemeCatalog};
use crate::app_state;

/// Whether any theme package was ever enabled in this process.
static HAD_PACKAGES: AtomicBool = AtomicBool::new(false);

/// The enabled theme packages a read was made for, as sorted `(id, version)` pairs.
pub(crate) type PackageKey = Vec<(String, String)>;

impl ThemeCatalog {
    /// Swaps in the themes of the enabled theme packages described by `key`.
    pub(crate) fn replace_packaged(
        &mut self,
        key: PackageKey,
        sets: Vec<(String, CustomThemeSet)>,
    ) {
        self.packaged = self.build_schemes(sets);
        self.packaged_key = key;
    }
}

/// The enabled theme packages of `inventory`, sorted.
fn package_key(inventory: &Inventory) -> PackageKey {
    let mut key: PackageKey = inventory
        .installed
        .iter()
        .filter(|addon| addon.enabled && addon.manifest.kind == AddonKind::Theme)
        .map(|addon| {
            (
                addon.manifest.id.clone(),
                addon.manifest.version.to_string(),
            )
        })
        .collect();
    key.sort();
    key
}

/// Theme set stem of one file: theme ids are `<package id>:<file path without .json>`.
fn stem(package: &str, file: &str) -> String {
    format!("{package}:{}", file.strip_suffix(".json").unwrap_or(file))
}

/// Parses the theme files of one package. A file that does not parse is skipped with a warning;
/// the checks at install time make this rare.
pub(super) fn parse_sources(
    package: &str,
    sources: Vec<ThemeSource>,
) -> Vec<(String, CustomThemeSet)> {
    sources
        .into_iter()
        .filter_map(
            |source| match serde_json::from_str::<CustomThemeSet>(&source.json) {
                Ok(set) => Some((stem(package, &source.file), set)),
                Err(error) => {
                    warn!(package, file = %source.file, %error, "Ignoring invalid package theme");
                    None
                }
            },
        )
        .collect()
}

/// Makes the catalog match the enabled theme packages of `inventory`. Cheap when nothing
/// changed; reads the package files on the background executor otherwise.
pub(crate) fn sync_package_themes(inventory: &Inventory, cx: &mut App) {
    let key = package_key(inventory);
    // Without theme packages, now and before, the catalog is not even read: a global read
    // here would make views that track the app state render again.
    if key.is_empty() && !HAD_PACKAGES.load(Ordering::Relaxed) {
        return;
    }
    HAD_PACKAGES.store(true, Ordering::Relaxed);
    if app_state::themes(cx).packaged_key == key {
        return;
    }
    if key.is_empty() {
        app_state::replace_package_themes(key, Vec::new(), cx);
        return;
    }
    cx.spawn(async move |cx| {
        let ids: Vec<String> = key.iter().map(|(id, _)| id.clone()).collect();
        let sets = cx
            .background_executor()
            .spawn(async move { read_packages(&ids) })
            .await;
        cx.update(|cx| app_state::replace_package_themes(key, sets, cx));
    })
    .detach();
}

fn read_packages(ids: &[String]) -> Vec<(String, CustomThemeSet)> {
    let store = match AddonStore::for_user() {
        Ok(store) => store,
        Err(error) => {
            warn!(%error, "Could not open the extension store for themes");
            return Vec::new();
        }
    };
    let mut sets = Vec::new();
    for id in ids {
        match store.theme_sources(id) {
            Ok(sources) => sets.extend(parse_sources(id, sources)),
            Err(error) => warn!(package = %id, %error, "Could not read the themes of a package"),
        }
    }
    sets
}

#[cfg(test)]
mod tests;
