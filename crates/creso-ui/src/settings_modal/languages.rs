//! Settings → Languages: installing missing language packs, and the list of all of them.

use creso_kit::component::ActiveTheme;
use creso_kit::{Context, Div};

use super::SettingsModalState;
use super::section::{SettingsSection, settings_page, settings_query_matches};
use crate::workspace::{CresoWorkspace, extension_pages};

const KEYWORDS: &[&str] = &[
    "language",
    "languages",
    "language packs",
    "language add-ons",
];

/// Settings → Languages page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_languages(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section =
        SettingsSection::new(tr_key!("settings.languages.languages"), query, KEYWORDS);
    section.row(
        tr_key!("settings.shared.install_missing_languages_automatically"),
        &[
            "install",
            "download",
            "syntax highlighting",
            "don't ask again",
        ],
        |label| {
            ws.render_toggle_row(
                label,
                tr!("settings.languages.installs_the_language_when_you_open"),
                "settings-suggest-language-packs",
                ws.config.suggest_language_packs,
                cx,
                |ws, _, cx| crate::workspace::language_prompt::toggle_suggestions(ws, cx),
            )
        },
    );
    // A search for the page itself shows all of it, one for a language only that language.
    let filter = if settings_query_matches(query, KEYWORDS) {
        ""
    } else {
        query
    };
    settings_page([
        section.finish(cx.theme().muted_foreground),
        extension_pages::render_languages(ws, &settings.extensions, filter, cx),
    ])
}
