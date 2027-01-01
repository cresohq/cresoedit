//! Which extensions the page lists, and under which heading.

use std::collections::BTreeSet;

use creso_extensions::Extension;
use creso_extensions::addons::{
    AddonKind, AddonManifest, COLOR_PICKER, InstalledAddon, Inventory, Release,
};

use super::super::filter::matches;
use super::super::updates;
use super::Addons;

/// One extension of the page.
#[derive(Clone, Copy)]
pub(in super::super) struct Row<'a> {
    pub(in super::super) manifest: &'a AddonManifest,
    pub(in super::super) installed: Option<&'a InstalledAddon>,
    /// Installed, but this CresoEdit cannot run it.
    pub(in super::super) broken: bool,
    /// Installed as a package of the old extensions folder, which an install replaces.
    pub(in super::super) unmanaged: bool,
    /// The catalog's version, never for a development folder.
    pub(in super::super) release: Option<&'a Release>,
}

impl<'a> Row<'a> {
    /// The installed version, whether it runs or not.
    pub(in super::super) fn current(&self) -> Option<&'a AddonManifest> {
        (self.installed.is_some() || self.broken).then_some(self.manifest)
    }

    /// The release **Install** or **Update** brings.
    pub(in super::super) fn offer(&self) -> Option<&'a Release> {
        self.release
            .filter(|release| updates::offer(self.current(), &release.manifest))
    }

    /// Whether the search finds it: by name, ID, description, or the name of one of its settings.
    pub(super) fn matches(&self, filter: &str) -> bool {
        let manifest = self.manifest;
        let mut fields = vec![
            manifest.name.as_str(),
            manifest.id.as_str(),
            manifest.description.as_str(),
        ];
        fields.extend(manifest.settings.iter().map(|item| item.title.as_str()));
        fields.extend(manifest.mcp_servers.iter().map(|item| item.name.as_str()));
        matches(filter, &fields)
    }
}

/// The two groups of the page.
pub(in super::super) struct Listing<'a> {
    pub(in super::super) installed: Vec<Row<'a>>,
    pub(in super::super) available: Vec<Row<'a>>,
}

impl<'a> Listing<'a> {
    pub(in super::super) fn find(&self, id: &str) -> Option<Row<'a>> {
        self.installed
            .iter()
            .chain(&self.available)
            .find(|row| row.manifest.id == id)
            .copied()
    }
}

/// Every extension on this computer and in the loaded catalog. `local` are the packages of the
/// old extensions folder.
pub(in super::super) fn listing<'a>(addons: &'a Addons, local: &[Extension]) -> Listing<'a> {
    let mut installed = installed_rows(addons.inventory.as_ref(), |id| addons.release(id));
    let taken: BTreeSet<&str> = installed
        .iter()
        .map(|row| row.manifest.id.as_str())
        .collect();
    let bundled = addons
        .bundled_color_picker
        .as_ref()
        .filter(|manifest| !taken.contains(manifest.id.as_str()));
    let offered = offered_ids(
        addons.releases().iter().map(|release| &release.manifest),
        &taken,
    );
    let (unmanaged, mut available): (Vec<_>, Vec<_>) = offered
        .into_iter()
        // The bundled package also installs without the catalog.
        .filter(|id| bundled.is_none() || *id != COLOR_PICKER)
        .filter_map(|id| addons.release(id))
        .map(|release| (&release.manifest, Some(release)))
        .chain(bundled.map(|manifest| (manifest, addons.release(COLOR_PICKER))))
        .map(|(manifest, release)| Row {
            manifest,
            installed: None,
            broken: false,
            unmanaged: local.iter().any(|package| package.id == manifest.id),
            release,
        })
        .partition(|row| row.unmanaged);
    installed.extend(unmanaged);
    sort(&mut installed);
    sort(&mut available);
    Listing {
        installed,
        available,
    }
}

/// The extensions on this computer by name; those that do not run come first.
fn installed_rows<'a>(
    inventory: Option<&'a Inventory>,
    release: impl Fn(&str) -> Option<&'a Release>,
) -> Vec<Row<'a>> {
    let Some(inventory) = inventory else {
        return Vec::new();
    };
    let running = inventory.installed.iter().map(|addon| Row {
        manifest: &addon.manifest,
        installed: Some(addon),
        broken: false,
        unmanaged: false,
        release: addon
            .development
            .is_none()
            .then(|| release(&addon.manifest.id))
            .flatten(),
    });
    let broken = inventory.incompatible.iter().map(|manifest| Row {
        manifest,
        installed: None,
        broken: true,
        unmanaged: false,
        release: release(&manifest.id),
    });
    let mut rows: Vec<_> = running.chain(broken).collect();
    sort(&mut rows);
    rows
}

fn sort(rows: &mut [Row<'_>]) {
    rows.sort_by_cached_key(|row| {
        (
            !row.broken,
            row.manifest.name.to_lowercase(),
            row.manifest.id.clone(),
        )
    });
}

/// IDs of catalog entries that are neither languages nor on this computer, each once.
fn offered_ids<'a>(
    catalog: impl Iterator<Item = &'a AddonManifest>,
    taken: &BTreeSet<&str>,
) -> BTreeSet<&'a str> {
    catalog
        .filter(|manifest| manifest.kind != AddonKind::Language)
        .map(|manifest| manifest.id.as_str())
        .filter(|id| !taken.contains(id))
        .collect()
}

#[cfg(test)]
mod tests;
