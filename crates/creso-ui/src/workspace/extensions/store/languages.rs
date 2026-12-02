use std::sync::Arc;

use creso_core::language_addons::{ADDONS, AddonSpec};
use creso_extensions::addons::{Release, StoreCatalog};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::{
    Anchor, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, rems,
};

use crate::language_addons::{AddonState, LanguageAddons};

use super::{CresoWorkspace, matches_type, message};

impl CresoWorkspace {
    pub(in crate::workspace::extensions) fn render_language_extensions(
        &self,
        filter: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let catalog = self.extensions.addons.catalog.as_ref();
        let mut matches = ADDONS
            .iter()
            .filter(|spec| {
                let manifest = catalog
                    .and_then(|catalog| catalog.language_release(spec.id))
                    .map(|release| &release.manifest);
                matches_type(
                    filter,
                    "language",
                    &[
                        spec.name,
                        spec.id,
                        spec.file_types,
                        manifest.map_or("Syntax highlighting", |manifest| &manifest.description),
                    ],
                )
            })
            .peekable();
        matches.peek()?;

        let theme = cx.theme();
        let header = div()
            .flex()
            .items_center()
            .gap_1p5()
            .border_b_1()
            .border_color(theme.border)
            .px_1()
            .py_1()
            .child(Icon::new(IconName::Code).xsmall().text_color(theme.primary))
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Languages"),
            )
            .children((filter == "type:language").then(|| {
                Button::new("extensions-install-all-languages")
                    .xsmall()
                    .label("Install all")
                    .accessibility_label("Install all languages")
                    .disabled(!cx.global::<LanguageAddons>().can_install_all())
                    .on_click(|_, _, cx| LanguageAddons::install_all(cx))
            }));

        Some(
            div()
                .flex()
                .flex_col()
                .mt_1()
                .child(header)
                .children(matches.map(|spec| self.render_language_extension(spec, cx))),
        )
    }

    fn render_language_extension(&self, spec: &'static AddonSpec, cx: &Context<'_, Self>) -> Div {
        let status = cx.global::<LanguageAddons>().status(spec.id);
        let (action, version, error) = match status {
            AddonState::Installed {
                version,
                operation_error,
            } => (
                self.render_installed_language_actions(spec, version)
                    .into_any_element(),
                Some(version.as_str()),
                operation_error.as_deref(),
            ),
            AddonState::Available => (
                install_button(spec, "Install").into_any_element(),
                None,
                None,
            ),
            AddonState::Failed(error) => (
                install_button(spec, "Retry").into_any_element(),
                None,
                Some(error.as_str()),
            ),
            AddonState::Loading => (message("Checking…", cx).into_any_element(), None, None),
            AddonState::Installing => (message("Installing…", cx).into_any_element(), None, None),
            AddonState::Updating(_) => (message("Updating…", cx).into_any_element(), None, None),
            AddonState::Removing(_) => (message("Removing…", cx).into_any_element(), None, None),
        };

        let theme = cx.theme();
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .border_b_1()
            .border_color(theme.border.opacity(0.65))
            .px_1()
            .py_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .child(spec.name),
                    )
                    .child(div().flex_shrink_0().child(action)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .text_xs()
                    .line_height(rems(1.0))
                    .text_color(theme.muted_foreground)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(theme.mono_font_family.clone())
                            .child(spec.file_types),
                    )
                    .children(version.map(|version| {
                        let tooltip = format!("Installed · {version}");
                        div()
                            .id(format!("language-version-{}", spec.id))
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .child(
                                Icon::new(IconName::Check)
                                    .xsmall()
                                    .text_color(theme.success),
                            )
                            .child(div().max_w(rems(4.5)).truncate().child(version.to_owned()))
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip.clone()).build(window, cx)
                            })
                    })),
            )
            .children(error.map(|error| {
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(error.to_owned())
            }))
    }

    fn render_installed_language_actions(&self, spec: &'static AddonSpec, version: &str) -> Div {
        let manage_label = format!("Manage {}", spec.name);
        div()
            .flex()
            .items_center()
            .gap_1()
            .children(
                self.language_update(spec, version)
                    .map(|(catalog, release)| {
                        Button::new(format!("extension-update-language-{}", spec.id))
                            .xsmall()
                            .label("Update")
                            .accessibility_label(format!("Update {}", spec.name))
                            .on_click(move |_, _, cx| {
                                LanguageAddons::update(
                                    spec,
                                    Arc::clone(&catalog),
                                    release.clone(),
                                    cx,
                                );
                            })
                    }),
            )
            .child(
                Button::new(format!("extension-manage-language-{}", spec.id))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(IconName::Ellipsis))
                    .accessibility_label(manage_label.clone())
                    .tooltip(manage_label)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        menu.item(PopupMenuItem::new("Remove").on_click(move |_, _, cx| {
                            LanguageAddons::remove(spec, cx);
                        }))
                    }),
            )
    }

    fn language_update(
        &self,
        spec: &AddonSpec,
        version: &str,
    ) -> Option<(Arc<StoreCatalog>, Release)> {
        let catalog = self.extensions.addons.catalog.as_ref()?;
        let release = catalog.language_release(spec.id)?;
        (release.manifest.version > version.parse().ok()?)
            .then(|| (Arc::clone(catalog), release.clone()))
    }
}

fn install_button(spec: &'static AddonSpec, label: &'static str) -> Button {
    Button::new(format!("extension-install-language-{}", spec.id))
        .xsmall()
        .label(label)
        .accessibility_label(format!("{label} {}", spec.name))
        .on_click(move |_, _, cx| LanguageAddons::install(spec, cx))
}
