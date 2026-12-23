use super::section::{SettingsSection, settings_page};
use crate::app_icons::AppIconAsset;
use crate::workspace::CresoWorkspace;
use creso_core::UI_SCALE_STEP;
use creso_core::app_icon::{AppIconChoice, LEGACY_ICON_ID};
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{
    Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, img, px, rems,
};

impl CresoWorkspace {
    pub(super) fn render_settings_appearance_page(
        &self,
        settings: &super::SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut theme = SettingsSection::new("Theme & zoom", query, &[]);
        theme.row("Color scheme", &["theme", "color theme"], |label| {
            self.render_color_scheme_row(label, cx)
        });
        theme.row("App icon", &["logo", "dock icon"], |label| {
            self.render_app_icon_row(label, settings.show_icon_choices, cx)
        });
        theme.row("Open themes folder", &["theme directory"], |label| {
            Self::directory_button("themes", label, cx)
        });
        theme.row("Interface zoom", &["scale", "ui zoom"], |label| {
            self.render_scale_setting_row(label, cx)
        });

        let mut status = SettingsSection::new("Status bar", query, &["status_bar"]);
        status.row(
            "Visible items",
            &[
                "git branch",
                "git profile",
                "encoding",
                "cursor position",
                "status bar",
                "line ending",
            ],
            |label| {
                self.render_setting_row(
                    label,
                    "Choose what appears in the status bar at the bottom of the window",
                    Button::new("settings-status-items")
                        .small()
                        .label("Customize…")
                        .on_click(cx.listener(|ws, event: &gpui_kit::ClickEvent, window, cx| {
                            ws.open_status_bar_context_menu(event.position(), window, cx);
                        })),
                    cx,
                )
            },
        );
        settings_page([
            theme.finish(cx.theme().muted_foreground),
            self.render_settings_icons(query, cx),
            self.render_settings_sidebar_section(query, cx),
            status.finish(cx.theme().muted_foreground),
        ])
    }

    fn render_color_scheme_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let name = crate::app_state::themes(cx)
            .get(self.active_theme_id())
            .map_or_else(
                || self.config.theme_id.clone(),
                |s| s.config.name.to_string(),
            );

        self.render_setting_row(
            label,
            crate::actions::shortcut_text("Preview and select ({open_theme_picker})"),
            Button::new("settings-theme-picker")
                .small()
                .label(name)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_theme_picker(window, cx);
                })),
            cx,
        )
    }

    fn render_scale_setting_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let scale_pct = (self.config.ui_scale * 100.0).round();
        self.render_setting_row(
            label,
            crate::actions::shortcut_text(
                "Zoom this window only, including the sidebar ({zoom_in} / {zoom_out} / {zoom_reset})",
            ),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(Self::render_step_button(
                    "settings-scale-dec",
                    "−",
                    cx,
                    |this, window, cx| this.adjust_ui_scale(-UI_SCALE_STEP, window, cx),
                ))
                .child(
                    div()
                        .w(rems(3.25))
                        .flex()
                        .justify_center()
                        .text_xs()
                        .child(format!("{scale_pct:.0} %")),
                )
                .child(Self::render_step_button(
                    "settings-scale-inc",
                    "+",
                    cx,
                    |this, window, cx| this.adjust_ui_scale(UI_SCALE_STEP, window, cx),
                ))
                .child(Self::render_step_button(
                    "settings-scale-reset",
                    "Reset",
                    cx,
                    Self::reset_ui_scale,
                )),
            cx,
        )
    }

    fn render_app_icon_row(
        &self,
        label: &'static str,
        expanded: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let name = match &self.config.app_icon {
            AppIconChoice::FollowTheme => "Match theme".to_owned(),
            AppIconChoice::Fixed(id) if id == LEGACY_ICON_ID => "Legacy".to_owned(),
            AppIconChoice::Fixed(id) => crate::app_state::themes(cx)
                .get(id)
                .map_or_else(|| id.clone(), |theme| theme.config.name.to_string()),
        };
        let row = self.render_setting_row(
            label,
            "Use a fixed icon or match the current theme",
            div()
                .flex()
                .items_center()
                .gap_2()
                .children(self.app_icon_image(rems(1.75)))
                .child(div().min_w(px(0.0)).text_xs().child(name))
                .child(
                    Button::new("settings-change-app-icon")
                        .small()
                        .label(if expanded { "Hide icons" } else { "Change…" })
                        .on_click(cx.listener(|ws, _, _, cx| {
                            if let Some(crate::modals::ActiveModal::Settings(state)) =
                                &mut ws.modal.active
                            {
                                state.show_icon_choices = !state.show_icon_choices;
                                cx.notify();
                            }
                        })),
                ),
            cx,
        );
        if !expanded {
            return row;
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(row)
            .child(self.app_icon_grid(cx))
    }

    fn app_icon_grid(&self, cx: &Context<'_, Self>) -> Div {
        let choice = &self.config.app_icon;
        let follow = crate::app_icons::resolve(&AppIconChoice::FollowTheme, self.active_theme_id());
        let mut tiles = div().flex().flex_wrap().gap_2();
        tiles = tiles.child(Self::render_app_icon_tile(
            follow,
            "Match theme".into(),
            AppIconChoice::FollowTheme,
            *choice == AppIconChoice::FollowTheme,
            cx,
        ));
        let themes = crate::app_state::themes(cx);
        for icon in crate::app_icons::all() {
            let name: SharedString = if icon.id == LEGACY_ICON_ID {
                "Legacy".into()
            } else {
                themes
                    .get(&icon.id)
                    .map_or_else(|| icon.id.clone(), |theme| theme.config.name.clone())
            };
            let active = matches!(choice, AppIconChoice::Fixed(id) if *id == *icon.id);
            let pick = AppIconChoice::Fixed(icon.id.to_string());
            tiles = tiles.child(Self::render_app_icon_tile(
                Some(icon),
                name,
                pick,
                active,
                cx,
            ));
        }
        tiles
    }

    fn render_app_icon_tile(
        icon: Option<&AppIconAsset>,
        name: SharedString,
        pick: AppIconChoice,
        active: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let border = if active { theme.primary } else { theme.border };
        let hover = theme.secondary_hover;
        let text = if active {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        div()
            .id(ElementId::Name(
                format!("settings-app-icon-{}", pick.as_str()).into(),
            ))
            .w(rems(6.5))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .p_1()
            .rounded_md()
            .border_2()
            .border_color(border)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .children(icon.map(|icon| img(icon.path.clone()).size(rems(2.5))))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .truncate()
                    .text_xs()
                    .text_color(text)
                    .child(name),
            )
            .on_click(cx.listener(move |ws, _, window, cx| {
                if ws.config.app_icon == pick {
                    return;
                }
                ws.config.app_icon = pick.clone();
                ws.refresh_appearance(window, cx);
                ws.persist_config_async(cx);
                cx.notify();
            }))
    }
}
