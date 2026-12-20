//! One signed catalog request, one recovery prompt, and one update toast across startup windows.
use super::{CresoWorkspace, trust, update_ui, updates};
use creso_extensions::addons::{Inventory, Release, StoreCatalog};
use futures_util::{FutureExt, future::Shared};
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
};
use gpui_kit::{Context, Global, Task, Window};
use gpui_kit::{ParentElement, SharedString, Styled, div};
use std::sync::Arc;

type CatalogRequest = Shared<Task<Result<Arc<StoreCatalog>, String>>>;

#[derive(Default)]
struct Recovery {
    fetch: Option<CatalogRequest>,
    shown: bool,
    /// A window decided on the start toast for extension updates.
    announced: bool,
}
impl Global for Recovery {}

/// Whether no window has decided on this start's extension update toast yet.
pub(super) fn announcing(cx: &gpui_kit::App) -> bool {
    !cx.try_global::<Recovery>()
        .is_some_and(|recovery| recovery.announced)
}

/// Claims the start toast for this window; `false` when another window already did.
pub(super) fn claim_announcement(cx: &mut gpui_kit::App) -> bool {
    let recovery = cx.default_global::<Recovery>();
    !std::mem::replace(&mut recovery.announced, true)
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
pub(super) fn check_extension_updates(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.extensions.addons.prune_update_toast() {
        cx.notify();
    }
    let state = &ws.extensions.addons;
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
    if announce && claim_announcement(cx) {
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
    let recovery = cx.default_global::<Recovery>();
    let Some((title, detail)) =
        updates::notice(&key, state.deferred.as_deref(), recovery.shown, &names)
    else {
        return;
    };
    recovery.shown = true;
    let generation = state.generation;
    let answer = crate::modals::ConfirmDialog::new("extension-recovery", title)
        .detail(detail)
        .secondary("Later")
        .primary("Update all")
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
        dialog
            .centered()
            .w((rem * 44.).min(viewport.width * 0.94))
            .h((rem * 32.).min(viewport.height * 0.8))
            .title("Trust and update these extensions?")
            .child(div().flex_none().child(detail.clone()))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel-updates")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("confirm-updates")
                            .primary()
                            .label("Update all")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = this.update(cx, |ws, cx| {
                                    if ws.addon_generation() != generation {
                                        return;
                                    }
                                    ws.open_filtered_extensions("", window, cx);
                                    super::batch::enqueue(ws, releases.to_vec(), window, cx);
                                });
                            }),
                    ),
            )
    });
}
