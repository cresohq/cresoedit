use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;
use creso_core::UI_SCALE_STEP;
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

impl CresoWorkspace {
    pub(super) fn render_settings_appearance_page(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut theme = SettingsSection::new("Theme & zoom", query, &[]);
        theme.row("Color scheme", &["theme", "color theme"], |label| {
            self.render_color_scheme_row(label, cx)
        });
        theme.row("Open themes folder", &["theme directory"], |label| {
            Self::directory_button("themes", label, cx)
        });
        theme.row("Interface zoom", &["scale", "ui zoom"], |label| {
            self.render_scale_setting_row(label, cx)
        });

        settings_page([
            theme.finish(cx.theme().muted_foreground),
            self.render_settings_icons(query, cx),
            self.render_settings_sidebar_section(query, cx),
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
}
