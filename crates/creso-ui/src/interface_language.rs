//! Applies the `language` setting to the interface texts, the component library, and the app menus.

use creso_i18n::Language;
use gpui_kit::App;
use tracing::warn;

/// Makes the language with this code the active one.
pub(crate) fn activate(code: &str) {
    let language = resolve(code);
    if !language.code().eq_ignore_ascii_case(code.trim()) {
        warn!(code, "Unknown interface language, using English");
    }
    gpui_kit::component::set_locale(language.component_locale());
    language.activate();
}

/// Switches a running app to the language with this code: app menus and every open window.
pub(crate) fn apply(code: &str, cx: &mut App) {
    if resolve(code) != Language::active() {
        activate(code);
        crate::menu::install_app_menus(cx);
        crate::menu::install_dock_menu(cx);
        cx.refresh_windows();
    }
}

/// The language with this code, or English when the app does not have it.
fn resolve(code: &str) -> Language {
    Language::from_code(code.trim()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_language_falls_back_to_english() {
        assert_eq!(resolve("en"), Language::default());
        assert_eq!(resolve("tlh"), Language::default());
        assert_eq!(resolve(""), Language::default());
    }

    #[test]
    fn a_code_matches_without_regard_to_case_and_spaces() {
        assert_eq!(resolve(" EN-xa ").code(), "en-XA");
    }
}
