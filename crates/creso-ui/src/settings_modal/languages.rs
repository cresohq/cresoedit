use super::section::{SettingsSection, settings_query_matches};
use crate::workspace::CresoWorkspace;
use creso_core::language_addons::ADDONS;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::{Sizable, button::Button};
use gpui_kit::{Context, Div, IntoElement};

impl CresoWorkspace {
    pub(super) fn render_settings_languages(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let language_matches = ADDONS
            .iter()
            .any(|spec| settings_query_matches(query, &[spec.name, spec.id, spec.file_types]));
        let query = if language_matches { "" } else { query };
        let mut section = SettingsSection::new(
            "Languages",
            query,
            &["syntax highlighting", "language add-ons"],
        );
        section.row("Manage language extensions", &[], |label| {
            self.render_language_extensions_row(label, cx)
        });
        section.row(
            "Suggest missing language packs",
            &["install", "prompt", "toast", "don't ask again"],
            |label| {
                self.render_setting_row(
                    label,
                    "Offer to install the language pack when you open a file that needs it; turning this on also asks again about languages you dismissed",
                    Self::render_switch(
                        "settings-suggest-language-packs",
                        label,
                        self.config.suggest_language_packs,
                        cx,
                        |ws, _, cx| crate::workspace::language_prompt::toggle_suggestions(ws, cx),
                    ),
                    cx,
                )
            },
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_language_extensions_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        self.render_setting_row(
            label,
            "Install and update syntax highlighting in Extensions",
            Button::new("settings-open-language-extensions")
                .small()
                .label("Open Extensions")
                .on_click(cx.listener(|ws, _, window, cx| ws.open_language_extensions(window, cx)))
                .into_any_element(),
            cx,
        )
    }
}
