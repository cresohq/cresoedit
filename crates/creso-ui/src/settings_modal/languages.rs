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
            tr_key!("settings.languages.languages"),
            query,
            &["syntax highlighting", "language add-ons"],
        );
        section.row(
            tr_key!("settings.languages.manage_language_extensions"),
            &[],
            |label| self.render_language_extensions_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.suggest_missing_language_packs"),
            &["install", "prompt", "toast", "don't ask again"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.languages.offer_to_install_the_language_pack"),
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
            tr!("settings.languages.install_and_update_syntax_highlighting"),
            Button::new("settings-open-language-extensions")
                .small()
                .label(tr!("settings.languages.open_extensions"))
                .on_click(cx.listener(|ws, _, window, cx| ws.open_language_extensions(window, cx)))
                .into_any_element(),
            cx,
        )
    }
}
