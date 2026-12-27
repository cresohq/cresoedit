use super::section::SettingsSection;
use crate::theme::installed_fonts;
use crate::workspace::CresoWorkspace;
use creso_core::font::available_mono_fonts;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

impl CresoWorkspace {
    pub(super) fn add_font_settings(
        &self,
        section: &mut SettingsSection<'_>,
        cx: &Context<'_, Self>,
    ) {
        section.row(
            tr_key!("settings.shared.editor_font"),
            &["monospace", "typeface", "font family"],
            |label| self.render_font_family_row(label, cx),
        );
        section.row(tr_key!("settings.shared.editor_font_size"), &[], |label| {
            self.render_font_setting_row(label, cx)
        });
    }

    fn render_font_family_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let current = cx.theme().mono_font_family.to_string();
        let mut names = available_mono_fonts(installed_fonts(cx));
        if !names.contains(&current.as_str()) {
            names.push(&current);
        }
        let choices = names
            .into_iter()
            .map(|name| (name.to_owned(), name.to_owned()))
            .collect();
        let dropdown = Self::choice_menu(
            "settings-font",
            choices,
            &current,
            cx,
            |ws, id, window, cx| {
                ws.config.editor_font_family = id;
                ws.refresh_appearance(window, cx);
                ws.persist_config_async(cx);
            },
        );

        self.render_setting_row(
            label,
            tr!("settings.font.installed_monospace_fonts"),
            dropdown,
            cx,
        )
    }

    fn render_font_setting_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let font_px = self.config.font_size;
        self.render_setting_row(
            label,
            tr!("settings.font.size_of_the_monospace_font_in"),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(Self::render_step_button(
                    "settings-font-dec",
                    "−",
                    cx,
                    |this, _, cx| this.adjust_font_size(-1.0, cx),
                ))
                .child(
                    div()
                        .w(rems(3.25))
                        .flex()
                        .justify_center()
                        .text_xs()
                        .child(tr!(
                            "settings.font.px",
                            font_px = format_args!("{font_px:.0}")
                        )),
                )
                .child(Self::render_step_button(
                    "settings-font-inc",
                    "+",
                    cx,
                    |this, _, cx| this.adjust_font_size(1.0, cx),
                )),
            cx,
        )
    }
}
