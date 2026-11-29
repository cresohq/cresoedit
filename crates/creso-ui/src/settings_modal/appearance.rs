use super::settings_query_matches;
use crate::workspace::CresoWorkspace;
use creso_core::UI_SCALE_STEP;
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

impl CresoWorkspace {
    pub(super) fn render_settings_appearance_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let name = crate::app_state::themes(cx)
            .get(self.active_theme_id())
            .map_or_else(
                || self.config.theme_id.clone(),
                |s| s.config.name.to_string(),
            );

        let show_theme = settings_query_matches(
            query,
            &[
                "appearance",
                "color",
                "theme",
                "scheme",
                "color scheme",
                "preview and select",
                "themes",
            ],
        );
        let show_zoom = settings_query_matches(
            query,
            &["appearance", "interface zoom", "zoom", "scale", "ui"],
        );

        let mut section = div().flex().flex_col().gap_2();
        if query.is_empty() {
            section = section.child(div().text_xs().text_color(muted).child("APPEARANCE"));
        }
        if show_theme {
            section = section
                .child(
                    self.render_setting_row(
                        "Color scheme",
                        "Preview and select (⌘⇧K)",
                        Button::new("settings-theme-picker")
                            .small()
                            .label(name)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_theme_picker(window, cx);
                            })),
                        cx,
                    ),
                )
                .child(Self::directory_button("themes", "Open themes folder", cx));
        }
        if show_zoom {
            section = section.child(self.render_scale_setting_row(cx));
        }
        section
    }

    fn render_scale_setting_row(&self, cx: &Context<'_, Self>) -> Div {
        let scale_pct = (self.config.ui_scale * 100.0).round();
        self.render_setting_row(
            "Interface zoom",
            "Zoom the entire editor, including the sidebar (⌘+ / ⌘- / ⌘0)",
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
