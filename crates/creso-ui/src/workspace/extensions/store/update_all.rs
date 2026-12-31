//! Which installed extensions the catalog can update, and when the start toast announces them.
//!
//! The start toast lists only installed extensions that still run. Incompatible ones keep their
//! own "needs an update" dialog (`recovery`), so one start never announces an extension twice.

use creso_extensions::addons::{AddonManifest, Release};

use super::{Addons, updates};
use crate::language_addons::LanguageAddons;

/// File remembering the update set the user answered with **Later**.
const DISMISSED_FILE: &str = "extension-updates-dismissed";

/// Start-toast state of one window.
#[derive(Default)]
pub(super) struct UpdateNotice {
    pub(super) count: usize,
    /// Key of the update set last dismissed with **Later** (read with the inventory).
    pub(super) dismissed: Option<String>,
    /// The open toast, with the releases it offers.
    pub(super) toast: Option<UpdateToast>,
}

/// An open "extension updates available" toast.
pub(super) struct UpdateToast {
    pub(super) releases: Vec<Release>,
    pub(super) key: String,
}

impl UpdateToast {
    pub(super) fn title(&self) -> String {
        title(self.releases.len())
    }

    pub(super) fn detail(&self) -> String {
        let names: Vec<_> = self
            .releases
            .iter()
            .map(|release| release.manifest.name.as_str())
            .collect();
        detail(&names)
    }
}

impl Addons {
    /// Installed extensions that come from the catalog (not a development folder or a GitHub
    /// release, which keep **Check for Updates**).
    fn catalog_installed(&self) -> impl Iterator<Item = &AddonManifest> {
        self.installed()
            .iter()
            .filter(|addon| addon.development.is_none() && addon.source.is_none())
            .map(|addon| &addon.manifest)
    }

    /// Releases that update an installed or incompatible extension, for **Update all**.
    pub(super) fn available_updates(&self, languages: &LanguageAddons) -> Vec<&Release> {
        let broken = self
            .inventory
            .iter()
            .flat_map(|inventory| &inventory.incompatible);
        let mut releases = self.announced_updates(languages);
        releases.extend(outdated(
            broken,
            |id| self.release(id),
            |release| &release.manifest,
        ));
        releases
    }

    /// Releases the start toast offers: installed extensions that still run.
    pub(super) fn announced_updates(&self, languages: &LanguageAddons) -> Vec<&Release> {
        let mut releases = outdated(
            self.catalog_installed(),
            |id| self.release(id),
            |release| &release.manifest,
        );
        if let Some(catalog) = &self.catalog {
            releases.extend(languages.updates(catalog).map(|(_, release)| release));
        }
        releases
    }

    /// Drops toast entries that were installed meanwhile; closes the toast when none are left.
    pub(super) fn refresh_updates(&mut self, languages: &LanguageAddons) {
        self.updates.count = self.available_updates(languages).len();
        let Some(mut toast) = self.updates.toast.take() else {
            return;
        };
        let pending = self.announced_updates(languages);
        let before = toast.releases.len();
        toast.releases.retain(|release| {
            pending.iter().any(|r| {
                r.manifest.id == release.manifest.id
                    && r.manifest.version == release.manifest.version
            })
        });
        if !toast.releases.is_empty() {
            if before != toast.releases.len() {
                toast.key = key(toast.releases.iter().map(|r| &r.manifest));
            }
            self.updates.toast = Some(toast);
        }
    }
}

/// Items whose catalog manifest updates the matching extension in `installed`.
fn outdated<'a, R>(
    installed: impl IntoIterator<Item = &'a AddonManifest>,
    release: impl Fn(&str) -> Option<&'a R>,
    manifest: impl Fn(&'a R) -> &'a AddonManifest,
) -> Vec<&'a R> {
    installed
        .into_iter()
        .filter_map(|current| {
            release(&current.id).filter(|item| still_pending(Some(current), manifest(item)))
        })
        .collect()
}

/// Whether `offered` still updates the installed extension `current`.
pub(super) fn still_pending(current: Option<&AddonManifest>, offered: &AddonManifest) -> bool {
    current.is_some() && updates::offer(current, offered)
}

/// Whether the batch installer can skip `release`: that version or a newer one is installed.
pub(super) fn is_current(installed: Option<&AddonManifest>, release: &AddonManifest) -> bool {
    installed.is_some_and(|current| current.version >= release.version)
}

/// Identifies a set of offered versions, independent of their order.
pub(super) fn key<'a>(offered: impl IntoIterator<Item = &'a AddonManifest>) -> String {
    let mut lines: Vec<_> = offered
        .into_iter()
        .map(|manifest| format!("{}@{}", manifest.id, manifest.version))
        .collect();
    lines.sort_unstable();
    lines.join("\n")
}

/// Whether the start toast shows: something to offer that was not dismissed with **Later**.
pub(super) fn announce(key: &str, dismissed: Option<&str>, count: usize) -> bool {
    count > 0 && dismissed != Some(key)
}

pub(super) fn title(count: usize) -> String {
    tr_n!("extensions.update_all.extension_updates_available", count)
}

/// Names the updates; more than four end with "and N more".
pub(super) fn detail(names: &[&str]) -> String {
    const NAMED: usize = 4;
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        _ if names.len() > NAMED => {
            let shown = names.get(..NAMED - 1).unwrap_or_default().join(", ");
            tr!(
                "extensions.update_all.and_more",
                shown,
                named = names.len() - (NAMED - 1)
            )
        }
        [rest @ .., last] => tr!("extensions.update_all.and", rest = rest.join(", "), last),
    }
}

fn dismissed_path() -> std::path::PathBuf {
    creso_core::addons_dir().join(DISMISSED_FILE)
}

/// Reads the dismissed update set; `None` without a saved one.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(super) fn read_dismissed() -> Option<String> {
    std::fs::read_to_string(dismissed_path()).ok()
}

/// Saves `key` as the dismissed update set.
pub(super) fn save_dismissed(key: &str) {
    if let Err(error) = creso_core::atomic_write(&dismissed_path(), key.as_bytes()) {
        tracing::warn!(%error, "Could not save the dismissed extension updates");
    }
}

#[cfg(test)]
mod tests;
