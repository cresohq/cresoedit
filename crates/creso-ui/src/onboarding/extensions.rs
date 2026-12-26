//! Optional official extensions wizard step: fetches the signed catalog lazily when the step
//! opens, builds a platform-compatible checklist of official (`creso.*`) extensions with
//! one-line descriptions and download sizes, keeps everything unchecked by default (and already
//! installed extensions read-only), and hands selected releases to the extension store on finish.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use creso_core::format_disk_size;
use creso_extensions::addons::{AddonKind, AddonManifest, Release, StoreCatalog, is_community_id};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable as _};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, ScrollHandle, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px, rems,
};

use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use crate::workspace::extensions::addon_store;

/// One official extension row in the onboarding checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExtensionChecklistItem {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) version: String,
    pub(crate) size_bytes: Option<u64>,
    pub(crate) installed: bool,
}

/// Interactive state held for the Extensions step while the wizard is open.
#[derive(Default)]
pub(crate) struct ExtensionsStepState {
    /// Extension IDs checked by the user to install after finishing the wizard.
    pub(crate) selected: BTreeSet<String>,
    /// Download sizes discovered via `HEAD` when a signed catalog entry omits `size`.
    pub(crate) probed_sizes: HashMap<String, u64>,
    /// Whether a background download-size probe is currently in flight.
    pub(crate) probing_sizes: bool,
    pub(crate) scroll: ScrollHandle,
}

/// Catalog release fields needed to build the onboarding checklist without GPUI or network.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExtensionOffer<'a> {
    pub(crate) manifest: &'a AddonManifest,
    pub(crate) size: Option<u64>,
}

/// Builds the platform-compatible official extension checklist from catalog releases.
///
/// Includes only official (`!is_community`), non-language, compatible releases, deduplicated to
/// the newest version per ID and sorted alphabetically by display name. Already-installed
/// extensions are marked `installed: true` so re-running setup never uninstalls them.
#[must_use]
pub(crate) fn build_extension_checklist(
    releases: &[Release],
    installed_ids: &BTreeSet<String>,
    probed_sizes: &HashMap<String, u64>,
) -> Vec<ExtensionChecklistItem> {
    let offers: Vec<ExtensionOffer<'_>> = releases
        .iter()
        .map(|release| ExtensionOffer {
            manifest: &release.manifest,
            size: release.size,
        })
        .collect();
    build_checklist_from_offers(&offers, installed_ids, probed_sizes)
}

/// Pure checklist builder over [`ExtensionOffer`] slices (testable without constructing private
/// [`Release`] fields).
#[must_use]
pub(crate) fn build_checklist_from_offers(
    offers: &[ExtensionOffer<'_>],
    installed_ids: &BTreeSet<String>,
    probed_sizes: &HashMap<String, u64>,
) -> Vec<ExtensionChecklistItem> {
    let mut latest_by_id: BTreeMap<&str, ExtensionOffer<'_>> = BTreeMap::new();
    for &offer in offers {
        if is_community_id(&offer.manifest.id)
            || offer.manifest.kind == AddonKind::Language
            || !offer.manifest.compatible()
        {
            continue;
        }
        let id = offer.manifest.id.as_str();
        latest_by_id
            .entry(id)
            .and_modify(|current| {
                if offer.manifest.version > current.manifest.version {
                    *current = offer;
                }
            })
            .or_insert(offer);
    }

    let mut items: Vec<ExtensionChecklistItem> = latest_by_id
        .into_values()
        .map(|offer| {
            let id = offer.manifest.id.clone();
            let size_bytes = offer.size.or_else(|| probed_sizes.get(&id).copied());
            ExtensionChecklistItem {
                installed: installed_ids.contains(&id),
                id,
                name: offer.manifest.name.clone(),
                description: offer.manifest.description.clone(),
                version: offer.manifest.version.to_string(),
                size_bytes,
            }
        })
        .collect();
    items.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    items
}

/// Selects the latest compatible official [`Release`] for each checked extension that is not
/// already installed.
#[must_use]
pub(crate) fn selected_releases_to_install(
    releases: &[Release],
    selected_ids: &BTreeSet<String>,
    installed_ids: &BTreeSet<String>,
) -> Vec<Release> {
    let mut latest_by_id: BTreeMap<&str, &Release> = BTreeMap::new();
    for release in releases {
        let id = release.manifest.id.as_str();
        if !selected_ids.contains(id)
            || installed_ids.contains(id)
            || release.is_community()
            || release.manifest.kind == AddonKind::Language
            || !release.manifest.compatible()
        {
            continue;
        }
        latest_by_id
            .entry(id)
            .and_modify(|current| {
                if release.manifest.version > current.manifest.version {
                    *current = release;
                }
            })
            .or_insert(release);
    }
    latest_by_id.into_values().cloned().collect()
}

/// Formats a download size in bytes for the checklist pill.
#[must_use]
pub(crate) fn format_download_size(bytes: u64) -> String {
    format_disk_size(bytes)
}

/// Starts fetching the signed catalog (and download sizes if already fetched) when the
/// Extensions step opens.
pub(super) fn enter_step(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    addon_store::ensure_addon_catalog(ws, window, cx);
    probe_missing_sizes_if_ready(ws, window, cx);
}

/// Probes download sizes in the background for compatible official extensions whose catalog
/// entries did not embed a byte size.
pub(crate) fn probe_missing_sizes_if_ready(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let Some(catalog) = addon_store::addon_catalog(ws).map(Arc::clone) else {
        return;
    };
    let (probing, already_known) = match &ws.modal.active {
        Some(ActiveModal::Onboarding(state)) => (
            state.extensions.probing_sizes,
            state.extensions.probed_sizes.clone(),
        ),
        _ => return,
    };
    if probing {
        return;
    }

    let targets: Vec<Release> = official_latest_releases(catalog.releases())
        .into_iter()
        .filter(|release| {
            release.size.is_none() && !already_known.contains_key(&release.manifest.id)
        })
        .cloned()
        .collect();
    if targets.is_empty() {
        return;
    }

    if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
        state.extensions.probing_sizes = true;
    }

    cx.spawn_in(window, async move |this, cx| {
        let probed = cx
            .background_executor()
            .spawn(async move { probe_sizes_in_parallel(&catalog, &targets) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
                state.extensions.probing_sizes = false;
                if !probed.is_empty() {
                    state.extensions.probed_sizes.extend(probed);
                    cx.notify();
                }
            }
        });
    })
    .detach();
}

fn official_latest_releases(releases: &[Release]) -> Vec<&Release> {
    let mut by_id: BTreeMap<&str, &Release> = BTreeMap::new();
    for release in releases {
        if release.is_community()
            || release.manifest.kind == AddonKind::Language
            || !release.manifest.compatible()
        {
            continue;
        }
        by_id
            .entry(release.manifest.id.as_str())
            .and_modify(|current| {
                if release.manifest.version > current.manifest.version {
                    *current = release;
                }
            })
            .or_insert(release);
    }
    by_id.into_values().collect()
}

fn probe_sizes_in_parallel(catalog: &StoreCatalog, targets: &[Release]) -> HashMap<String, u64> {
    std::thread::scope(|scope| {
        #[expect(
            clippy::needless_collect,
            reason = "every HEAD probe thread must start before the first one is joined"
        )]
        let handles: Vec<_> = targets
            .iter()
            .map(|release| {
                scope.spawn(move || {
                    catalog
                        .probe_download_size(release)
                        .map(|size| (release.manifest.id.clone(), size))
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok().flatten())
            .collect()
    })
}

/// Renders the optional official extensions checklist step.
pub(super) fn render_step(
    ws: &CresoWorkspace,
    step_state: &ExtensionsStepState,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let catalog = addon_store::addon_catalog(ws);
    let checking = addon_store::addon_catalog_checking(ws);
    let catalog_error = addon_store::addon_catalog_error(ws);
    let installed_ids = addon_store::installed_addon_ids(ws);

    let body = catalog.map_or_else(
        || {
            if checking {
                div()
                    .px_3()
                    .py_4()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!(
                        "onboarding.extensions.loading_official_extensions_from_the"
                    ))
            } else {
                render_offline_state(catalog_error, cx)
            }
        },
        |catalog| {
            let items = build_extension_checklist(
                catalog.releases(),
                &installed_ids,
                &step_state.probed_sizes,
            );
            render_checklist(&items, step_state, cx)
        },
    );

    let selected_count = step_state
        .selected
        .iter()
        .filter(|id| !installed_ids.contains(*id))
        .count();

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(tr!("onboarding.extensions.optional_official_extensions")),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(tr!(
                            "onboarding.extensions.choose_any_official_extensions_to"
                        )),
                ),
        )
        .child(body)
        .when(selected_count > 0, |el| {
            el.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr_n!(
                        "onboarding.extensions.extension_will_download_and_install_in",
                        selected_count
                    )),
            )
        })
}

fn render_checklist(
    items: &[ExtensionChecklistItem],
    step_state: &ExtensionsStepState,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    if items.is_empty() {
        return div()
            .px_3()
            .py_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr!(
                "onboarding.extensions.no_additional_official_extensions_are"
            ));
    }

    let mut list = div()
        .id("onboarding-extensions-list")
        .track_scroll(&step_state.scroll)
        .overflow_y_scroll()
        .max_h(rems(15.5))
        .flex()
        .flex_col()
        .gap_1p5();

    for (index, item) in items.iter().enumerate() {
        let checked = item.installed || step_state.selected.contains(&item.id);
        list = list.child(render_extension_row(index, item, checked, cx));
    }

    div().child(list)
}

fn render_extension_row(
    index: usize,
    item: &ExtensionChecklistItem,
    checked: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Stateful<Div> {
    let theme = cx.theme();
    let id_for_row = item.id.clone();
    let id_for_checkbox = item.id.clone();
    let installed = item.installed;

    div()
        .id(("onboarding-extension-row", index))
        .flex()
        .flex_row()
        .items_start()
        .gap_2p5()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(if checked && !installed {
            theme.muted_foreground
        } else {
            theme.border
        })
        .bg(if checked && !installed {
            theme.sidebar_accent
        } else {
            theme.popover
        })
        .when(!installed, |el| {
            el.cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary.opacity(0.7)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    toggle_extension_selection(this, &id_for_row, cx);
                }))
        })
        .child(
            div()
                .id(("onboarding-extension-check-wrap", index))
                .pt_0p5()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    Checkbox::new(("onboarding-extension-check", index))
                        .checked(checked)
                        .disabled(installed)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            toggle_extension_selection(this, &id_for_checkbox, cx);
                        })),
                ),
        )
        .child(render_extension_meta(item, cx))
}

fn render_extension_meta(item: &ExtensionChecklistItem, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .min_w(px(0.))
        .flex_1()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .truncate()
                        .child(item.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .children(item.size_bytes.map(|bytes| {
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format_download_size(bytes))
                        }))
                        .when(item.installed, |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .px_1p5()
                                    .rounded_sm()
                                    .bg(theme.secondary)
                                    .text_color(theme.success)
                                    .child(tr!("onboarding.shared.installed")),
                            )
                        }),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .truncate()
                .child(item.description.clone()),
        )
}

fn render_offline_state(error: Option<&str>, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .px_3()
        .py_3()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary.opacity(0.45))
        .child(
            div()
                .text_sm()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(tr!(
                    "onboarding.extensions.no_connection_to_the_extension_catalog"
                )),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!("onboarding.extensions.you_appear_to_be_offline_or")),
        )
        .children(error.map(|err| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .truncate()
                .child(err.to_owned())
        }))
        .child(
            div()
                .id("onboarding-extensions-offline-actions")
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    Button::new("onboarding-extensions-retry")
                        .xsmall()
                        .label(tr!("common.retry"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            addon_store::retry_addon_catalog(this, window, cx);
                        })),
                )
                .child(
                    Button::new("onboarding-extensions-later")
                        .xsmall()
                        .ghost()
                        .label(tr!("onboarding.extensions.install_later_in_extensions"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.advance_onboarding(window, cx);
                        })),
                ),
        )
}

fn toggle_extension_selection(
    ws: &mut CresoWorkspace,
    extension_id: &str,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let installed = addon_store::installed_addon_ids(ws);
    if !super::prefill::OnboardingPrefill::can_toggle_extension(&installed, extension_id) {
        return;
    }
    if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
        if !state.extensions.selected.remove(extension_id) {
            state.extensions.selected.insert(extension_id.to_owned());
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
