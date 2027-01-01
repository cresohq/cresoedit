//! The list of Settings → Languages: one line per language pack. Packs install on their own when
//! a file needs them ([`crate::workspace::language_prompt`]), so a row says little: a version
//! only with an update, and an error when something failed.

use std::sync::Arc;

use creso_core::language_addons::AddonSpec;
use creso_extensions::addons::{Release, StoreCatalog};
use creso_kit::assets::IconName;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::Input;
use creso_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use creso_kit::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled,
    div, rems,
};

use crate::language_addons::{AddonState, LanguageAddons};

use super::filter::matches;
use super::pages::{ExtensionPages, heading, search_text};
use super::{CresoWorkspace, message, update_ui};

/// The list. `query` is the search across all settings: with one, only the languages it finds
/// are listed, without the page's own controls.
pub(crate) fn render(
    ws: &CresoWorkspace,
    pages: &ExtensionPages,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let typed;
    let own_search = query.is_empty();
    let filter = if own_search {
        typed = search_text(pages.language_search(), cx);
        typed.as_str()
    } else {
        query
    };
    let addons = cx.global::<LanguageAddons>();
    let mut specs: Vec<_> = addons
        .specs()
        .filter(|spec| {
            matches(
                filter,
                &[
                    spec.name,
                    spec.id,
                    spec.file_types,
                    tr!("extensions.languages.syntax_highlighting"),
                ],
            )
        })
        .collect();
    if specs.is_empty() && !own_search {
        return None;
    }
    specs.sort_by_cached_key(|spec| spec.name.to_lowercase());
    let (installed, available): (Vec<_>, Vec<_>) = specs
        .into_iter()
        .partition(|spec| addons.status(spec.id).on_computer());

    let mut page = div().flex().flex_col().gap_3();
    if own_search {
        page = page.child(controls(ws, pages, cx));
    }
    if installed.is_empty() && available.is_empty() {
        return Some(page.child(message(
            tr!("extensions.languages.no_matching_languages"),
            cx,
        )));
    }
    let groups = [
        (tr!("extensions.shared.installed"), installed),
        (tr!("extensions.pages.available"), available),
    ];
    Some(
        page.children(
            groups
                .into_iter()
                .filter(|(_, specs)| !specs.is_empty())
                .map(|(title, specs)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(heading(title, cx))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .rounded_md()
                                .bg(cx.theme().sidebar)
                                .py_1()
                                .children(
                                    specs.into_iter().map(|spec| render_language(ws, spec, cx)),
                                ),
                        )
                }),
        ),
    )
}

fn controls(ws: &CresoWorkspace, pages: &ExtensionPages, cx: &Context<'_, CresoWorkspace>) -> Div {
    let addons = &ws.extensions.addons;
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .children(
                    pages
                        .language_search()
                        .map(|input| div().flex_1().min_w_0().child(Input::new(input))),
                )
                .children(update_ui::render_update_all_button(ws, cx))
                .child(
                    Button::new("languages-install-all")
                        .small()
                        .label(tr!("extensions.languages.install_all"))
                        .accessibility_label(tr!("extensions.languages.install_all_languages"))
                        .disabled(!cx.global::<LanguageAddons>().can_install_all())
                        .on_click(cx.listener(|ws, _, _, cx| {
                            if !ws.config.language_prompts_dismissed.is_empty() {
                                ws.config.language_prompts_dismissed.clear();
                                ws.persist_config_async(cx);
                            }
                            LanguageAddons::install_all(cx);
                        })),
                ),
        )
        // New languages and updates come from the catalog; the installed ones work without it.
        .children(
            addons
                .catalog_error
                .iter()
                .chain(&addons.preparing)
                .map(|text| message(text, cx)),
        )
}

/// What the right side of a row offers.
struct RowState {
    text: Option<String>,
    action: Option<AnyElement>,
    error: Option<String>,
}

fn row_state(
    ws: &CresoWorkspace,
    spec: &'static AddonSpec,
    cx: &Context<'_, CresoWorkspace>,
) -> RowState {
    let status = cx.global::<LanguageAddons>().status(spec.id);
    let busy = |text: &'static str| RowState {
        text: Some(text.to_owned()),
        action: None,
        error: None,
    };
    match status {
        AddonState::Installed {
            version,
            operation_error,
        } => {
            let update = ws.extensions.addons.catalog.as_ref().and_then(|catalog| {
                let release = catalog.language_release(spec.id)?;
                status.update_from(&release.manifest)?;
                Some((Arc::clone(catalog), release.clone()))
            });
            RowState {
                text: update
                    .as_ref()
                    .map(|(_, release)| format!("{version} → {}", release.manifest.version)),
                action: Some(installed_actions(spec, update, cx).into_any_element()),
                error: operation_error.clone(),
            }
        }
        AddonState::Available => RowState {
            text: None,
            action: Some(install_button(spec, tr!("common.install"), cx).into_any_element()),
            error: None,
        },
        AddonState::Failed(error) => RowState {
            text: None,
            action: Some(install_button(spec, tr!("common.retry"), cx).into_any_element()),
            error: Some(error.clone()),
        },
        AddonState::Loading => busy(tr!("extensions.languages.checking")),
        AddonState::Installing => busy(tr!("extensions.languages.installing")),
        AddonState::Updating(_) => busy(tr!("extensions.languages.updating")),
        AddonState::Removing(_) => busy(tr!("extensions.languages.removing")),
    }
}

fn render_language(
    ws: &CresoWorkspace,
    spec: &'static AddonSpec,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let state = row_state(ws, spec, cx);
    div()
        .debug_selector(|| format!("language-row-{}", spec.id))
        .flex()
        .flex_col()
        .px_2p5()
        .py_0p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_h(rems(1.625))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(
                    div()
                        .w(rems(10.))
                        .flex_shrink_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(spec.name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme.mono_font_family.clone())
                        .child(spec.file_types),
                )
                .children(state.text.map(|text| div().flex_shrink_0().child(text)))
                .children(state.action),
        )
        .children(
            state
                .error
                .map(|error| div().text_xs().text_color(theme.danger).child(error)),
        )
}

fn installed_actions(
    spec: &'static AddonSpec,
    update: Option<(Arc<StoreCatalog>, Release)>,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let remove = tr!("extensions.languages.remove", spec = spec.name);
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .children(update.map(|(catalog, release)| {
            Button::new(format!("language-update-{}", spec.id))
                .xsmall()
                .label(tr!("common.update"))
                .accessibility_label(tr!("extensions.languages.update", spec = spec.name))
                .on_click(move |_, _, cx| {
                    if let Some(task) =
                        LanguageAddons::update(spec, Arc::clone(&catalog), release.clone(), cx)
                    {
                        task.detach();
                    }
                })
        }))
        .child(
            Button::new(format!("language-remove-{}", spec.id))
                .xsmall()
                .ghost()
                .icon(Icon::new(IconName::Trash))
                .accessibility_label(remove.clone())
                .tooltip(remove)
                .on_click(cx.listener(move |ws, _, _, cx| {
                    // Without this, the next file of the language would bring it back.
                    if ws.config.dismiss_language_prompt(spec.id) {
                        ws.persist_config_async(cx);
                    }
                    LanguageAddons::remove(spec, cx);
                })),
        )
}

fn install_button(
    spec: &'static AddonSpec,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Button {
    Button::new(format!("language-install-{}", spec.id))
        .xsmall()
        .label(label)
        .accessibility_label(format!("{label} {}", spec.name))
        .on_click(cx.listener(move |ws, _, _, cx| {
            if ws.config.allow_language_prompt(spec.id) {
                ws.persist_config_async(cx);
            }
            LanguageAddons::install(spec, cx);
        }))
}
