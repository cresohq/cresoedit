//! One signed catalog request, one recovery prompt, and one update toast across startup windows.
use super::{CresoWorkspace, trust, update_ui, updates};
use creso_extensions::addons::{Inventory, Release, StoreCatalog};
use creso_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    scroll::ScrollableElement as _,
};
use creso_kit::{Context, Global, Task, WeakEntity, Window};
use creso_kit::{ParentElement, Pixels, SharedString, Styled, div, px};
use futures_util::{FutureExt, future::Shared};
use std::sync::Arc;

/// Height of the trust dialog without its detail text (padding, title, footer), in rem.
const TRUST_DIALOG_CHROME_REM: f32 = 7.;

type CatalogRequest = Shared<Task<Result<Arc<StoreCatalog>, String>>>;

#[derive(Default)]
struct Recovery {
    fetch: Option<CatalogRequest>,
    shown: bool,
    /// A window decided on the start toast for extension updates.
    announced: bool,
    /// Windows with an extension install batch still running.
    batches: Vec<WeakEntity<CresoWorkspace>>,
}
impl Global for Recovery {}

/// Whether no window has decided on this start's extension update toast yet.
pub(super) fn announcing(cx: &creso_kit::App) -> bool {
    !cx.try_global::<Recovery>()
        .is_some_and(|recovery| recovery.announced)
}

/// Claims the start toast for this window; `false` when another window already did.
pub(super) fn claim_announcement(cx: &mut creso_kit::App) -> bool {
    let recovery = cx.default_global::<Recovery>();
    !std::mem::replace(&mut recovery.announced, true)
}

/// Records whether `ws`'s install batch still runs, so no window decides on the "needs an
/// update" dialog from an inventory the batch is still changing.
pub(super) fn track_batch(running: bool, cx: &mut Context<'_, CresoWorkspace>) {
    let this = cx.weak_entity();
    let id = this.entity_id();
    let recovery = cx.default_global::<Recovery>();
    recovery
        .batches
        .retain(|batch| batch.entity_id() != id && batch.upgrade().is_some());
    if running {
        recovery.batches.push(this);
    }
}

/// Whether an extension change or install batch still runs in this or another window.
fn busy(ws: &CresoWorkspace, cx: &creso_kit::App) -> bool {
    let state = &ws.extensions.addons;
    state.change != super::Change::Idle
        || state.batch.has_pending_work()
        || cx.try_global::<Recovery>().is_some_and(|recovery| {
            recovery
                .batches
                .iter()
                .any(|batch| batch.upgrade().is_some())
        })
}

fn path() -> std::path::PathBuf {
    creso_core::addons_dir().join("extension-updates-later")
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(super) fn read_deferred(inventory: &Inventory) -> Option<String> {
    if inventory.incompatible.is_empty() {
        return None;
    }
    std::fs::read_to_string(path()).ok()
}

pub(super) fn fetch_catalog(
    ws: &mut CresoWorkspace,
    force: bool,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let state = &mut ws.extensions.addons;
    if state.checking_catalog {
        return;
    }
    state.checked_catalog = true;
    state.checking_catalog = true;
    state.catalog_error = None;
    cx.notify();
    let executor = cx.background_executor().clone();
    let recovery = cx.default_global::<Recovery>();
    if force
        && recovery
            .fetch
            .as_ref()
            .is_some_and(|task| task.peek().is_some())
    {
        recovery.fetch = None;
    }
    let task = recovery
        .fetch
        .get_or_insert_with(|| {
            executor
                .spawn(async {
                    StoreCatalog::fetch()
                        .map(Arc::new)
                        .map_err(|error| error.to_string())
                })
                .shared()
        })
        .clone();
    cx.spawn_in(window, async move |this, cx| {
        let result = task.await;
        let _ = this.update_in(cx, |ws, window, cx| {
            let state = &mut ws.extensions.addons;
            state.checking_catalog = false;
            match result {
                Ok(catalog) => {
                    crate::language_addons::LanguageAddons::catalog_loaded(&catalog, cx);
                    state.catalog = Some(catalog);
                    crate::onboarding::on_addon_catalog_loaded(ws, window, cx);
                    check_extension_updates(ws, window, cx);
                }
                Err(error) => state.catalog_error = Some(error),
            }
            cx.notify();
        });
    })
    .detach();
}

/// After the inventory or catalog loaded: the "needs an update" dialog for incompatible
/// extensions and, once per start with the setting on, the toast for the others.
pub(in crate::workspace) fn check_extension_updates(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let languages = cx.global::<crate::language_addons::LanguageAddons>();
    let state = &mut ws.extensions.addons;
    if let Some(catalog) = &languages.catalog
        && state
            .catalog
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, catalog))
    {
        state.catalog = Some(Arc::clone(catalog));
        state.checked_catalog = true;
        state.catalog_error = None;
    }
    state.refresh_updates(languages);
    let ready = languages.ready();
    let Some(inventory) = &state.inventory else {
        return;
    };
    let broken = !inventory.incompatible.is_empty();
    let announce = ws.config.auto_check_extension_updates && announcing(cx);
    if !broken && !announce {
        return;
    }
    if state.catalog.is_none() {
        ws.refresh_addon_catalog_if_needed(window, cx);
        return;
    }
    if broken {
        offer_recovery(ws, window, cx);
    }
    if announce && ready && claim_announcement(cx) {
        update_ui::announce(ws, cx);
    }
}

fn offer_recovery(ws: &CresoWorkspace, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let state = &ws.extensions.addons;
    let Some(inventory) = &state.inventory else {
        return;
    };
    let key = updates::key(creso_core::APP_VERSION, &inventory.incompatible);
    let releases: Vec<_> = inventory
        .incompatible
        .iter()
        .filter_map(|old| {
            state
                .release(&old.id)
                .filter(|r| updates::offer(Some(old), &r.manifest))
                .cloned()
        })
        .collect();
    let names: Vec<_> = releases.iter().map(|r| r.manifest.name.as_str()).collect();
    let busy = busy(ws, cx);
    let recovery = cx.default_global::<Recovery>();
    let Some((title, detail)) = updates::notice(
        &key,
        state.deferred.as_deref(),
        recovery.shown,
        busy,
        &names,
    ) else {
        return;
    };
    recovery.shown = true;
    let generation = state.generation;
    let answer = crate::modals::ConfirmDialog::new("extension-recovery", title)
        .detail(detail)
        .secondary(tr!("common.later"))
        .primary(tr!("extensions.shared.update_all"))
        .open(window, cx);
    // Only an explicit "Later" saves the reminder; a dismissal asks again next time.
    cx.spawn_in(window, async move |this, cx| match answer.await {
        Some(1) => {
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.addon_generation() == generation {
                    confirm_updates(ws, releases, window, cx);
                }
            });
        }
        Some(0) => {
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = creso_core::atomic_write(&path(), key.as_bytes()) {
                        tracing::warn!(%error,"Could not save extension reminder");
                    }
                })
                .await;
        }
        _ => {}
    })
    .detach();
}

/// The combined trust dialog for `releases`, then the batch installer.
pub(super) fn confirm_updates(
    ws: &CresoWorkspace,
    releases: Vec<Release>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let detail = releases
        .iter()
        .map(|release| {
            let manifest = &release.manifest;
            let installed = trust::installed_manifest(ws, &manifest.id);
            let (title, details, _) = trust::trust_prompt(
                manifest,
                installed.as_ref(),
                trust::Origin::Catalog,
                trust::TrustAction::Update,
            );
            format!("{title}\n{details}")
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let generation = ws.addon_generation();
    let detail = SharedString::from(detail);
    let this = cx.weak_entity();
    let releases = Arc::new(releases);
    window.open_dialog(cx, move |dialog, window, _| {
        let this = this.clone();
        let releases = releases.clone();
        let viewport = window.viewport_size();
        let rem = window.rem_size();
        let line_height = window.line_height();
        let available = (rem * 32.).min(viewport.height * 0.8) - rem * TRUST_DIALOG_CHROME_REM;
        // The dialog fits its content; the detail scrolls in whole lines, so its bottom edge
        // never cuts a line in half.
        dialog
            .centered()
            .w((rem * 44.).min(viewport.width * 0.94))
            .title(tr!("extensions.recovery.trust_and_update_these_extensions"))
            .child(
                div()
                    .w_full()
                    .max_h(whole_lines(available, line_height))
                    .line_height(line_height)
                    .overflow_y_scrollbar()
                    .child(detail.clone()),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel-updates")
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("confirm-updates")
                            .primary()
                            .label(tr!("extensions.shared.update_all"))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = this.update(cx, |ws, cx| {
                                    if ws.addon_generation() != generation {
                                        return;
                                    }
                                    super::pages::show_extensions(ws, "", window, cx);
                                    super::batch::enqueue(ws, releases.to_vec(), window, cx);
                                });
                            }),
                    ),
            )
    });
}

/// The tallest height up to `available` that holds whole lines of `line_height`, at least two.
fn whole_lines(available: Pixels, line_height: Pixels) -> Pixels {
    if line_height <= px(0.) {
        return available.max(px(0.));
    }
    let lines = (available / line_height).floor().max(2.);
    line_height * lines
}

#[cfg(test)]
mod tests {
    use super::whole_lines;
    use creso_kit::px;

    #[test]
    fn the_detail_height_is_a_whole_number_of_lines() {
        assert_eq!(whole_lines(px(400.), px(26.)), px(390.));
        assert_eq!(whole_lines(px(390.), px(26.)), px(390.));
        assert_eq!(whole_lines(px(415.9), px(26.)), px(390.));
    }

    #[test]
    fn a_short_window_still_shows_two_lines() {
        assert_eq!(whole_lines(px(30.), px(26.)), px(52.));
        assert_eq!(whole_lines(px(-80.), px(26.)), px(52.));
    }

    #[test]
    fn a_missing_line_height_keeps_the_available_height() {
        assert_eq!(whole_lines(px(300.), px(0.)), px(300.));
        assert_eq!(whole_lines(px(-5.), px(0.)), px(0.));
    }
}
