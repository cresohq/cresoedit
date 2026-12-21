//! Sequential background installation queue for extensions selected in the setup wizard.
//!
//! Each release runs through the same [`CresoWorkspace::change_addons`] pipeline as a normal
//! Extensions install so progress, installed state, and failures show in the Extensions sidebar.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use creso_extensions::addons::{InstalledAddon, Release, StoreCatalog};
use gpui_kit::{Context, Window};

use super::Change;
use crate::workspace::CresoWorkspace;

/// Currently loaded signed extension catalog, if fetched.
pub(crate) const fn addon_catalog(ws: &CresoWorkspace) -> Option<&Arc<StoreCatalog>> {
    ws.extensions.addons.catalog.as_ref()
}

/// Whether the signed extension catalog is currently being fetched.
pub(crate) const fn addon_catalog_checking(ws: &CresoWorkspace) -> bool {
    ws.extensions.addons.checking_catalog
}

/// Error from the last catalog fetch attempt, if any.
pub(crate) fn addon_catalog_error(ws: &CresoWorkspace) -> Option<&str> {
    ws.extensions.addons.catalog_error.as_deref()
}

/// IDs of extensions currently installed on disk.
pub(crate) fn installed_addon_ids(ws: &CresoWorkspace) -> BTreeSet<String> {
    ws.extensions
        .addons
        .installed()
        .iter()
        .map(|addon| addon.manifest.id.clone())
        .collect()
}

/// Extensions currently installed (empty until the inventory loaded).
pub(crate) fn installed_addons(ws: &CresoWorkspace) -> &[InstalledAddon] {
    ws.extensions.addons.installed()
}

/// Starts fetching the signed extension catalog if it has not been checked yet.
pub(crate) fn ensure_addon_catalog(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.refresh_addon_catalog_if_needed(window, cx);
}

/// Retries fetching the signed extension catalog (for example after an offline error).
pub(crate) fn retry_addon_catalog(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.refresh_addon_catalog(window, cx);
}

/// Queues official catalog releases selected in the setup wizard to install in the background.
pub(crate) fn queue_onboarding_extension_installs(
    ws: &mut CresoWorkspace,
    releases: Vec<Release>,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    enqueue(ws, releases, window, cx);
}

/// Pure outcome reported when a batch finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BatchSummary {
    Nothing,
    Installed(usize),
    Failed(String),
}

/// Queued onboarding extension installs and errors accumulated across the batch.
#[derive(Default)]
pub(super) struct BatchInstall {
    queue: VecDeque<Release>,
    /// Currently installing extension: `(id, display_name)`.
    active: Option<(String, String)>,
    total: usize,
    completed: usize,
    errors: Vec<String>,
}

impl BatchInstall {
    /// Whether a queued batch install has in-flight work, queued items, or a pending summary.
    pub(super) fn has_pending_work(&self) -> bool {
        self.active.is_some() || !self.queue.is_empty() || self.total > 0 || !self.errors.is_empty()
    }

    fn is_tracked(&self, id: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|(active_id, _)| active_id == id)
            || self.queue.iter().any(|queued| queued.manifest.id == id)
    }

    fn record_active_outcome(&mut self, error: Option<&str>) -> bool {
        let Some((_, name)) = self.active.take() else {
            return false;
        };
        self.completed += 1;
        if let Some(err) = error {
            self.errors.push(format!("{name}: {err}"));
        }
        true
    }

    /// The next queued release that is not installed at that version or newer yet.
    fn pop_next_pending(
        &mut self,
        mut is_current: impl FnMut(&Release) -> bool,
    ) -> Option<Release> {
        while let Some(release) = self.queue.pop_front() {
            if is_current(&release) {
                self.total = self.total.saturating_sub(1);
                continue;
            }
            return Some(release);
        }
        None
    }

    fn take_summary(&mut self) -> BatchSummary {
        if self.total == 0 && self.errors.is_empty() {
            return BatchSummary::Nothing;
        }
        let errors = std::mem::take(&mut self.errors);
        let total = self.total;
        self.total = 0;
        self.completed = 0;
        if errors.is_empty() {
            BatchSummary::Installed(total)
        } else {
            BatchSummary::Failed(errors.join(" · "))
        }
    }
}

/// Queues `releases` to install in the background after the setup wizard finishes.
pub(super) fn enqueue(
    ws: &mut CresoWorkspace,
    releases: Vec<Release>,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if releases.is_empty() {
        return;
    }
    for release in releases {
        let addons = &ws.extensions.addons;
        let id = release.manifest.id.as_str();
        let installed = addons.find(id).map(|addon| &addon.manifest);
        if super::update_all::is_current(installed, &release.manifest)
            || addons.batch.is_tracked(id)
        {
            continue;
        }
        ws.extensions.addons.batch.queue.push_back(release);
        ws.extensions.addons.batch.total += 1;
    }
    if ws.extensions.addons.batch.has_pending_work() {
        super::recovery::track_batch(true, cx);
    }
    pump_next(ws, window, cx);
}

/// Records the outcome of the in-flight batch item (if any) BEFORE a follow-up `load_addons`
/// runs, so an interleaved reload never drops or misattributes an install error.
pub(super) fn record_active_outcome(ws: &mut CresoWorkspace, error: Option<&str>) {
    if ws.extensions.addons.batch.record_active_outcome(error) {
        ws.extensions.addons.preparing = None;
    }
}

/// Starts the next queued install once the store is idle, or publishes the final batch summary.
pub(super) fn pump_next(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.extensions.addons.change != Change::Idle {
        return;
    }
    let addons = &mut ws.extensions.addons;
    let installed = addons
        .inventory
        .as_ref()
        .map_or(&[][..], |inventory| &inventory.installed);
    let Some(release) = addons.batch.pop_next_pending(|release| {
        let current = installed
            .iter()
            .find(|addon| addon.manifest.id == release.manifest.id)
            .map(|addon| &addon.manifest);
        super::update_all::is_current(current, &release.manifest)
    }) else {
        finish_batch(ws, cx);
        return;
    };
    let Some(catalog) = ws.extensions.addons.catalog.as_ref().map(Arc::clone) else {
        ws.extensions.addons.batch.queue.clear();
        ws.extensions.addons.batch.errors.push(String::from(
            "Extension catalog is not loaded; install extensions from the Extensions sidebar.",
        ));
        finish_batch(ws, cx);
        return;
    };

    let id = release.manifest.id.clone();
    let name = release.manifest.name.clone();
    let step = ws.extensions.addons.batch.completed + 1;
    let total = ws.extensions.addons.batch.total.max(step);
    let label = if total > 1 {
        format!("Installing {name} ({step}/{total})…")
    } else {
        format!("Installing {name}…")
    };
    ws.extensions.addons.batch.active = Some((id, name));
    ws.extensions.addons.preparing = Some(label.clone());
    ws.set_info(label);
    ws.change_addons(window, cx, move |store| store.install(&catalog, &release));
}

fn finish_batch(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    ws.extensions.addons.preparing = None;
    super::recovery::track_batch(false, cx);
    match ws.extensions.addons.batch.take_summary() {
        BatchSummary::Nothing => return,
        BatchSummary::Installed(total) => {
            let msg = if total == 1 {
                String::from("Installed 1 extension.")
            } else {
                format!("Installed {total} extensions.")
            };
            ws.extensions.addons.notice = Some(msg.clone());
            ws.set_info(msg);
        }
        BatchSummary::Failed(joined) => {
            ws.extensions.addons.local_error = Some(joined);
            ws.set_error("Some extensions failed to install — open Extensions for details.");
        }
    }
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::{BatchInstall, BatchSummary};

    #[test]
    fn tracks_active_item_dedup_errors_and_interleaved_reload() {
        let mut batch = BatchInstall::default();
        assert!(!batch.has_pending_work());

        batch.active = Some((String::from("creso.tables"), String::from("Creso Tables")));
        batch.total = 2;
        assert!(batch.is_tracked("creso.tables"));
        assert!(!batch.is_tracked("creso.hex-editor"));
        assert!(batch.has_pending_work());

        // First install fails, then an interleaved reload runs and succeeds (`active == None`).
        assert!(batch.record_active_outcome(Some("network timeout")));
        assert!(!batch.record_active_outcome(None));
        assert!(batch.has_pending_work());

        // Second install succeeds.
        batch.active = Some((String::from("creso.hex-editor"), String::from("Hex Editor")));
        assert!(batch.record_active_outcome(None));
        assert_eq!(
            batch.take_summary(),
            BatchSummary::Failed(String::from("Creso Tables: network timeout"))
        );
        assert!(!batch.has_pending_work());
    }

    #[test]
    fn summarizes_clean_batch_and_resets() {
        let mut batch = BatchInstall {
            active: Some((String::from("creso.tables"), String::from("Creso Tables"))),
            total: 1,
            ..BatchInstall::default()
        };
        assert!(batch.record_active_outcome(None));
        assert_eq!(batch.take_summary(), BatchSummary::Installed(1));
        assert_eq!(batch.take_summary(), BatchSummary::Nothing);
        assert!(!batch.has_pending_work());
    }
}
