//! Sequential background installation queue for setup and catalog updates.
//!
//! Each item uses its usual installer so progress, installed state, and failures show
//! in the Extensions sidebar. Language packs also activate in all open windows.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use crate::language_addons::LanguageAddons;
use creso_extensions::addons::{AddonKind, InstalledAddon, Release, StoreCatalog};
use creso_kit::{Context, Window};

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

    fn skip_active(&mut self) {
        if self.active.take().is_some() {
            self.total = self.total.saturating_sub(1);
        }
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
        ws.extensions.addons.batch.errors.push(String::from(tr!(
            "extensions.batch.extension_catalog_is_not_loaded"
        )));
        finish_batch(ws, cx);
        return;
    };

    let id = release.manifest.id.clone();
    let name = release.manifest.name.clone();
    let step = ws.extensions.addons.batch.completed + 1;
    let total = ws.extensions.addons.batch.total.max(step);
    let label = if total > 1 {
        tr!("extensions.batch.installing_2", name, step, total)
    } else {
        tr!("extensions.batch.installing", name)
    };
    ws.extensions.addons.batch.active = Some((id, name));
    ws.extensions.addons.preparing = Some(label.clone());
    ws.set_info(label);
    if release.manifest.kind == AddonKind::Language {
        update_language(ws, catalog, release, window, cx);
    } else {
        ws.change_addons(window, cx, move |store| store.install(&catalog, &release));
    }
}

/// Keep the queue serialized while the shared language installer activates the grammar.
fn update_language(
    ws: &mut CresoWorkspace,
    catalog: Arc<StoreCatalog>,
    release: Release,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let spec = cx
        .global::<LanguageAddons>()
        .updates(&catalog)
        .find_map(|(spec, candidate)| {
            (candidate.manifest.id == release.manifest.id
                && candidate.manifest.version == release.manifest.version)
                .then_some(spec)
        });
    let task = spec.and_then(|spec| LanguageAddons::update(spec, catalog, release, cx));
    let state = &mut ws.extensions.addons;
    state.change = Change::Running {
        reload_after: false,
    };
    state.local_error = None;
    state.notice = None;
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        let result = match task {
            Some(task) => Some(task.await),
            None => None,
        };
        let _ = this.update_in(cx, |ws, window, cx| {
            let state = &mut ws.extensions.addons;
            let reload = matches!(state.change, Change::Running { reload_after: true });
            state.change = Change::Idle;
            if let Some(error) = result {
                record_active_outcome(ws, error.as_deref());
            } else {
                // Another window already updated or removed this pack.
                state.batch.skip_active();
                state.preparing = None;
            }
            if reload {
                ws.load_addons(window, cx);
            } else {
                pump_next(ws, window, cx);
                super::recovery::check_extension_updates(ws, window, cx);
            }
            cx.notify();
        });
    })
    .detach();
}

fn finish_batch(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    ws.extensions.addons.preparing = None;
    super::recovery::track_batch(false, cx);
    match ws.extensions.addons.batch.take_summary() {
        BatchSummary::Nothing => return,
        BatchSummary::Installed(total) => {
            let msg = tr_n!("extensions.batch.installed_extensions", total);
            ws.extensions.addons.notice = Some(msg.clone());
            ws.set_info(msg);
        }
        BatchSummary::Failed(joined) => {
            ws.extensions.addons.local_error = Some(joined);
            ws.set_error(tr!(
                "extensions.batch.some_extensions_failed_to_install_open"
            ));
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
    fn already_updated_languages_do_not_count_as_installs() {
        let mut batch = BatchInstall {
            active: Some(("creso.language-blood".into(), "Blood".into())),
            total: 2,
            ..BatchInstall::default()
        };
        batch.skip_active();
        assert!(!batch.is_tracked("creso.language-blood"));
        batch.active = Some(("creso.tables".into(), "Tables".into()));
        assert!(batch.record_active_outcome(None));
        assert_eq!(batch.take_summary(), BatchSummary::Installed(1));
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
