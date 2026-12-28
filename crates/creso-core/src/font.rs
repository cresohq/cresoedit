//! Font choice is independent of color themes. Always return the installed spelling.

const FALLBACKS: &[&str] = &[
    "Geist Mono",
    "JetBrains Mono",
    "Fira Code",
    "SF Mono",
    "Menlo",
    "Monaco",
    "Consolas",
    "Courier New",
];
/// Monospace fonts that Linux distributions ship by default, tried after [`FALLBACKS`].
const LINUX_FALLBACKS: &[&str] = &[
    "DejaVu Sans Mono",
    "Ubuntu Mono",
    "Liberation Mono",
    "Noto Sans Mono",
    "monospace",
];
/// Other well-known monospace fonts offered in the settings picker.
const PICKER_EXTRAS: &[&str] = &[
    "Cascadia Code",
    "Iosevka",
    "IBM Plex Mono",
    "Source Code Pro",
    "DejaVu Sans Mono",
    "Ubuntu Mono",
    "Liberation Mono",
    "Noto Sans Mono",
];
/// Used when no known monospace font is installed. `.SystemUIFont` only exists on macOS; other
/// platforms would map it to a proportional font.
#[cfg(target_os = "macos")]
const SYSTEM: &str = ".SystemUIFont";
#[cfg(not(target_os = "macos"))]
const SYSTEM: &str = "monospace";

fn installed<'a>(candidate: &str, fonts: &'a [String]) -> Option<&'a str> {
    fonts
        .iter()
        .find(|font| font.eq_ignore_ascii_case(candidate))
        .map(String::as_str)
}

/// The first installed family whose name says it is monospaced (`… Mono`), for systems that
/// have none of the fonts this module knows by name.
fn any_installed_mono(fonts: &[String]) -> Option<&str> {
    fonts
        .iter()
        .find(|font| {
            font.split([' ', '-', '_'])
                .any(|word| word.eq_ignore_ascii_case("mono"))
        })
        .map(String::as_str)
}

pub fn resolve_mono_font(preferred: &str, installed_fonts: &[String]) -> String {
    preferred
        .split(',')
        .map(|name| name.trim().trim_matches(['\'', '"']))
        .chain(FALLBACKS.iter().copied())
        .chain(LINUX_FALLBACKS.iter().copied())
        .chain(PICKER_EXTRAS.iter().copied())
        .find_map(|name| installed(name, installed_fonts))
        .or_else(|| any_installed_mono(installed_fonts))
        .unwrap_or(SYSTEM)
        .to_owned()
}

pub fn available_mono_fonts(fonts: &[String]) -> Vec<&str> {
    FALLBACKS
        .iter()
        .chain(PICKER_EXTRAS)
        .filter_map(|name| installed(name, fonts))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preference_list_precedes_ordered_installed_fallbacks() {
        let fonts = ["Menlo", "Fira Code", "My Font"].map(String::from);
        assert_eq!(
            resolve_mono_font("missing, 'my font', Menlo", &fonts),
            "My Font"
        );
        assert_eq!(resolve_mono_font("Geist Mono", &fonts), "Fira Code");
        assert_eq!(resolve_mono_font("", &[]), SYSTEM);
        assert_eq!(available_mono_fonts(&fonts), ["Fira Code", "Menlo"]);
    }

    #[test]
    fn linux_systems_get_an_installed_monospace_font() {
        let fonts = [
            "Cantarell",
            "Noto Sans",
            "Noto Sans Mono",
            "DejaVu Sans Mono",
        ]
        .map(String::from);
        assert_eq!(resolve_mono_font("Geist Mono", &fonts), "DejaVu Sans Mono");
        assert_eq!(
            available_mono_fonts(&fonts),
            ["DejaVu Sans Mono", "Noto Sans Mono"]
        );

        let liberation = ["Liberation Sans", "Liberation Mono"].map(String::from);
        assert_eq!(resolve_mono_font("", &liberation), "Liberation Mono");
        let picker_only = ["Noto Sans", "Source Code Pro"].map(String::from);
        assert_eq!(resolve_mono_font("", &picker_only), "Source Code Pro");
    }

    #[test]
    fn windows_gets_consolas_before_courier_new() {
        let fonts = ["Arial", "Courier New", "Consolas", "Segoe UI"].map(String::from);
        assert_eq!(resolve_mono_font("Geist Mono", &fonts), "Consolas");
        assert_eq!(available_mono_fonts(&fonts), ["Consolas", "Courier New"]);
    }

    #[test]
    fn unknown_systems_fall_back_to_any_font_named_mono() {
        let fonts = ["Noto Sans", "Monoton", "Hack Nerd Font Mono", "Mononoki"].map(String::from);
        assert_eq!(resolve_mono_font("", &fonts), "Hack Nerd Font Mono");
        let proportional = ["Noto Sans", "Monoton"].map(String::from);
        assert_eq!(resolve_mono_font("", &proportional), SYSTEM);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_last_resort_is_not_the_macos_system_font() {
        assert_eq!(resolve_mono_font("", &[]), "monospace");
    }
}
