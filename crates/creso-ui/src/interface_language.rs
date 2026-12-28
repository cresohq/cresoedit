//! Applies the `language` setting to the interface texts, the component library, and the app menus.

use creso_i18n::Language;
use creso_kit::App;
use tracing::warn;

/// The language code to start with: `saved`, or on the first start the language of the system when
/// the interface is available in it. The setup wizard then opens in that language.
pub(crate) fn at_launch(saved: String, first_start: bool) -> String {
    if first_start {
        for_first_start(sys_locale::get_locales())
    } else {
        saved
    }
}

/// `system_locales` is in the user's order of preference.
fn for_first_start(system_locales: impl IntoIterator<Item = String>) -> String {
    system_locales
        .into_iter()
        .find_map(|locale| Language::for_system_locale(&locale))
        .unwrap_or_default()
        .code()
        .to_owned()
}

/// Makes the language with this code the active one.
pub(crate) fn activate(code: &str) {
    let language = resolve(code);
    if !language.code().eq_ignore_ascii_case(code.trim()) {
        warn!(code, "Unknown interface language, using English");
    }
    creso_kit::component::set_locale(language.component_locale());
    language.activate();
}

/// Switches a running app to the language with this code: app menus and every open window.
pub(crate) fn apply(code: &str, cx: &mut App) {
    if resolve(code) != Language::active() {
        activate(code);
        crate::menu::install_app_menus(cx);
        crate::menu::install_dock_menu(cx);
        creso_ui_shared::localized_input::refresh_placeholders(cx);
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
    fn the_first_start_follows_the_system_and_later_ones_the_setting() {
        let chosen = |locales: &[&str]| for_first_start(locales.iter().map(ToString::to_string));
        assert_eq!(chosen(&["zh-Hans-CN", "en-US"]), "zh-CN");
        assert_eq!(chosen(&["zh-Hant-HK", "zh-Hans-CN", "en"]), "zh-CN");
        assert_eq!(chosen(&["de-DE", "en-DE", "zh-Hans-DE"]), "en");
        assert_eq!(chosen(&["zh-Hant-TW"]), "en");
        assert_eq!(chosen(&[]), "en");
        assert_eq!(at_launch("zh-CN".to_owned(), false), "zh-CN");
    }

    #[test]
    fn a_code_matches_without_regard_to_case_and_spaces() {
        assert_eq!(resolve(" EN-xa ").code(), "en-XA");
    }
}
