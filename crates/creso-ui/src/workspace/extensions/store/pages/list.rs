//! The list of Settings → Extensions: search, **Installed** and **Discover**, one row each.

use creso_extensions::addons::{AddonManifest, AddonStore, COLOR_PICKER, Release};
use creso_kit::assets::IconName;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::Input;
use creso_kit::component::menu::{DropdownMenu, PopupMenuItem};
use creso_kit::component::switch::Switch;
use creso_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable};
use creso_kit::{
    Anchor, AnyElement, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};

use super::super::super::panel::{NATIVE_EXTENSION_PERMISSIONS, icon_button, message};
use super::super::{Change, community, developer, local_install, trust, update_ui, updates};
use super::{
    CresoWorkspace, ExtensionPages, Listing, Row, heading, listing, open_details, search_text,
};

/// The page's list. `query` is the search across all settings: with one, only the extensions it
/// finds are listed, without the page's own controls.
pub(crate) fn render(
    ws: &CresoWorkspace,
    pages: &ExtensionPages,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let typed;
    let own_search = query.is_empty();
    let filter = if own_search {
        typed = search_text(pages.search.as_ref().map(|search| &search.input), cx);
        typed.as_str()
    } else {
        query
    };
    let listing = all_rows(ws);
    let rows = |rows: &[Row<'_>]| -> Vec<AnyElement> {
        rows.iter()
            .filter(|row| row.matches(filter))
            .map(|row| render_row(ws, row, cx))
            .collect()
    };
    let searching = !filter.is_empty();
    let mut installed = Vec::new();
    if searching || !pages.discover {
        installed = rows(&listing.installed);
        installed.extend(local_rows(ws, filter, cx));
        installed.extend(developer::render_development_errors(ws, filter, cx));
    }
    let available = if searching || pages.discover {
        rows(&listing.available)
    } else {
        Vec::new()
    };
    let empty = installed.is_empty() && available.is_empty();
    if empty && !own_search {
        return None;
    }

    let mut page = div().flex().flex_col().gap_3();
    if own_search {
        page = page.child(controls(ws, pages, searching, cx));
    }
    if empty {
        return Some(page.child(message(empty_text(ws, pages, searching), cx)));
    }
    Some(
        page.children(group(
            searching.then(|| tr!("extensions.shared.installed")),
            installed,
            cx,
        ))
        .children(group(
            searching.then(|| tr!("extensions.pages.available")),
            available,
            cx,
        )),
    )
}

pub(in super::super) fn all_rows(ws: &CresoWorkspace) -> Listing<'_> {
    listing(&ws.extensions.addons, &ws.extensions.catalog.extensions)
}

fn empty_text(ws: &CresoWorkspace, pages: &ExtensionPages, searching: bool) -> &'static str {
    let addons = &ws.extensions.addons;
    if searching {
        tr!("extensions.panel.no_matching_extensions")
    } else if !pages.discover {
        tr!("extensions.pages.none_installed")
    } else if addons.catalog.is_some() {
        tr!("extensions.pages.all_installed")
    } else {
        // Why there is no catalog is said above the list.
        tr!("extensions.pages.catalog_not_loaded")
    }
}

fn group(
    title: Option<&'static str>,
    rows: Vec<AnyElement>,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    (!rows.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .children(title.map(|title| heading(title, cx)))
            .children(rows)
    })
}

/// Search, updates, other ways to install, what is going on, and the two tabs.
fn controls(
    ws: &CresoWorkspace,
    pages: &ExtensionPages,
    searching: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let search = div()
        .flex()
        .items_center()
        .gap_1()
        .children(
            pages
                .search
                .as_ref()
                .map(|search| div().flex_1().min_w_0().child(Input::new(&search.input))),
        )
        .children(update_ui::render_update_all_button(ws, cx))
        .child(
            icon_button(
                "extensions-reload",
                IconName::RefreshCw,
                tr!("extensions.panel.refresh_extensions"),
            )
            .disabled(ws.extensions.discovering)
            .on_click(cx.listener(|ws, _, window, cx| {
                ws.reload_extensions(window, cx);
                ws.refresh_addon_catalog(window, cx);
            })),
        )
        .child(install_menu(cx));
    let tab = |id: &'static str, label: &'static str, discover: bool| {
        let active = pages.discover == discover;
        let button = Button::new(id).small().label(label).selected(active);
        // Without a surface of its own, the other tab recedes.
        let button = if active { button } else { button.ghost() };
        div()
            .debug_selector(move || id.into())
            .child(button.on_click(cx.listener(move |ws, _, _, cx| {
                if let Some(pages) = super::pages_mut(ws) {
                    pages.discover = discover;
                }
                cx.notify();
            })))
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(search)
        .children(developer::render_url_field(ws, cx))
        .children(
            CresoWorkspace::addon_status_messages(&ws.extensions.addons)
                .into_iter()
                .chain(ws.extensions.discovery_error.as_deref())
                .chain(ws.extensions.catalog.errors.iter().map(String::as_str))
                .map(|text| message(text, cx)),
        )
        // A search looks through both.
        .when(!searching, |controls| {
            controls.child(
                div()
                    .flex()
                    .gap_1()
                    .child(tab(
                        "extensions-tab-installed",
                        tr!("extensions.shared.installed"),
                        false,
                    ))
                    .child(tab(
                        "extensions-tab-discover",
                        tr!("extensions.pages.discover"),
                        true,
                    )),
            )
        })
}

/// The `⋯` menu: packages from outside the catalog and the developer's folders.
fn install_menu(cx: &Context<'_, CresoWorkspace>) -> impl IntoElement + use<> {
    type Run = fn(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>);
    let workspace = cx.weak_entity();
    icon_button(
        "extensions-more",
        IconName::Ellipsis,
        tr!("extensions.pages.more_ways_to_install"),
    )
    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
        let item = |label: &'static str, run: Run| {
            let workspace = workspace.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = workspace.update(cx, |ws, cx| run(ws, window, cx));
            })
        };
        menu.item(item(
            tr!("extensions.panel.install_from_url"),
            developer::toggle_url_field,
        ))
        .item(item(
            tr!("extensions.panel.install_zip"),
            |_, window, cx| local_install::import_addon(window, cx, false),
        ))
        .item(item(
            tr!("extensions.panel.install_trusted_native_zip"),
            |_, window, cx| local_install::import_addon(window, cx, true),
        ))
        .separator()
        .item(item(
            tr!("extensions.panel.load_extension_folder"),
            |_, window, cx| local_install::load_extension_folder(window, cx),
        ))
        .item(item(
            tr!("extensions.panel.open_extensions_folder"),
            |_, window, cx| CresoWorkspace::open_extensions_folder(window, cx),
        ))
    })
}

/// Packages in the old extensions folder that the add-on store does not know.
fn local_rows(
    ws: &CresoWorkspace,
    filter: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Vec<AnyElement> {
    ws.extensions
        .catalog
        .extensions
        .iter()
        .filter(|extension| ws.unmanaged_addon_matches(&extension.name, &extension.id, filter))
        .map(|extension| {
            let look = RowLook {
                icon: IconName::Puzzle,
                name: extension.name.clone(),
                badge: None,
                line: NATIVE_EXTENSION_PERMISSIONS.text().to_owned(),
                line_color: cx.theme().muted_foreground,
            };
            let target = extension.clone();
            row_look(look, cx)
                .child(
                    Button::new(format!("extension-package-{}", extension.id))
                        .label(tr!("extensions.shared.open"))
                        .small()
                        .on_click(cx.listener(move |ws, _, window, cx| {
                            ws.open_extension_in_sidebar(&target, window, cx);
                        })),
                )
                .into_any_element()
        })
        .collect()
}

/// What a row shows before its controls.
pub(in super::super) struct RowLook {
    pub(in super::super) icon: IconName,
    pub(in super::super) name: String,
    /// Small text behind the name.
    pub(in super::super) badge: Option<String>,
    pub(in super::super) line: String,
    pub(in super::super) line_color: Hsla,
}

/// Icon, name, and one line of text; the caller adds the controls.
pub(in super::super) fn row_look(look: RowLook, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let name = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_shrink_0()
                .max_w_full()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.foreground)
                .child(look.name),
        )
        .children(look.badge.map(|badge| {
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(badge)
        }));
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_2p5()
        .py_1p5()
        .rounded_md()
        .bg(theme.sidebar)
        .child(
            Icon::new(look.icon)
                .small()
                .flex_shrink_0()
                .text_color(theme.muted_foreground),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(name)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(look.line_color)
                        .child(look.line),
                ),
        )
}

pub(in super::super) fn icon(manifest: &AddonManifest) -> IconName {
    if manifest.document_icon == Some(creso_extensions::ExtensionIcon::Notebook) {
        IconName::NotebookPen
    } else if !manifest.editors.is_empty() {
        IconName::FileText
    } else if !manifest.themes.is_empty() {
        IconName::Eye
    } else {
        IconName::Puzzle
    }
}

/// The one line under the name, and whether it asks for attention.
fn line(row: &Row<'_>) -> (String, bool) {
    if let Some(why) = row.manifest.incompatibility() {
        return (updates::reason(why, row.offer().is_some()), true);
    }
    match (row.current(), row.offer()) {
        (Some(current), Some(release)) => (
            format!("{} → {}", current.version, release.manifest.version),
            true,
        ),
        _ => (row.manifest.description.clone(), false),
    }
}

fn render_row(ws: &CresoWorkspace, row: &Row<'_>, cx: &Context<'_, CresoWorkspace>) -> AnyElement {
    let theme = cx.theme();
    let (line, attention) = line(row);
    let badge = if row
        .installed
        .is_some_and(|addon| addon.development.is_some())
    {
        Some(tr!("extensions.shared.development").to_owned())
    } else {
        row.release
            .filter(|release| release.is_community())
            .map(|release| community::community_label(release.source.as_ref()))
    };
    let look = RowLook {
        icon: icon(row.manifest),
        name: row.manifest.name.clone(),
        badge,
        line,
        line_color: if attention {
            theme.warning
        } else {
            theme.muted_foreground
        },
    };
    let id = row.manifest.id.clone();
    let hover = theme.secondary_hover;
    let selector = format!("extension-row-{id}");
    row_look(look, cx)
        .id(format!("extension-row-{id}"))
        .debug_selector(move || selector)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_click(cx.listener(move |ws, _, window, cx| {
            open_details(ws, id.clone(), window, cx);
        }))
        .child(row_controls(ws, row, cx))
        .child(
            Icon::new(IconName::ChevronRight)
                .xsmall()
                .flex_shrink_0()
                .text_color(theme.muted_foreground),
        )
        .into_any_element()
}

/// **Install** or **Update**, and the switch of an installed extension.
pub(in super::super) fn row_controls(
    ws: &CresoWorkspace,
    row: &Row<'_>,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement + use<> {
    div()
        .id(format!("extension-controls-{}", row.manifest.id))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        // The rest of the row opens the details.
        .on_click(|_, _, cx| cx.stop_propagation())
        .children(install_control(ws, row, cx))
        .children(enabled_switch(ws, row, cx))
}

fn enabled_switch(
    ws: &CresoWorkspace,
    row: &Row<'_>,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<impl IntoElement + use<>> {
    let addon = row.installed?;
    let id = addon.manifest.id.clone();
    let selector = format!("extension-switch-{id}");
    Some(
        div().debug_selector(move || selector).child(
            Switch::new(format!("extension-enabled-{id}"))
                .small()
                .checked(addon.enabled)
                .disabled(ws.extensions.addons.change != Change::Idle)
                .accessibility_label(tr!("extensions.pages.enable", name = addon.manifest.name))
                .on_change(cx.listener(move |ws, enable: &bool, window, cx| {
                    let (id, enable) = (id.clone(), *enable);
                    ws.change_addons(window, cx, move |store| store.set_enabled(&id, enable));
                })),
        ),
    )
}

/// **Install** or **Update**, when there is something to install.
fn install_control(
    ws: &CresoWorkspace,
    row: &Row<'_>,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Button> {
    let addons = &ws.extensions.addons;
    let button = |label: &'static str| {
        Button::new(format!("addon-install-{}", row.manifest.id))
            .small()
            .label(label)
            .disabled(addons.change != Change::Idle)
    };
    if let Some(release) = row.offer() {
        let release: Release = release.clone();
        let label = if row.current().is_some() || row.unmanaged {
            tr!("common.update")
        } else {
            tr!("common.install")
        };
        return Some(
            button(label).on_click(cx.listener(move |ws, _, window, cx| {
                trust::install_from_catalog(ws, release.clone(), window, cx);
            })),
        );
    }
    let bundled = row.current().is_none()
        && row.manifest.id == COLOR_PICKER
        && addons
            .inventory
            .as_ref()
            .is_some_and(|inventory| inventory.bundled_color_available);
    bundled.then(|| {
        button(tr!("common.install")).on_click(cx.listener(|ws, _, window, cx| {
            ws.change_addons(window, cx, AddonStore::restore_color_picker);
        }))
    })
}
