//! Font choice is independent of color themes. Always return the installed spelling.

const FALLBACKS: &[&str] = &[
    "Geist Mono",
    "JetBrains Mono",
    "Fira Code",
    "SF Mono",
    "Menlo",
    "Monaco",
    "Courier New",
];
const SYSTEM: &str = ".SystemUIFont";

fn installed<'a>(candidate: &str, fonts: &'a [String]) -> Option<&'a str> {
    fonts
        .iter()
        .find(|font| font.eq_ignore_ascii_case(candidate))
        .map(String::as_str)
}

pub fn resolve_mono_font(preferred: &str, installed_fonts: &[String]) -> String {
    preferred
        .split(',')
        .map(|name| name.trim().trim_matches(['\'', '"']))
        .chain(FALLBACKS.iter().copied())
        .find_map(|name| installed(name, installed_fonts))
        .unwrap_or(SYSTEM)
        .to_owned()
}

pub fn available_mono_fonts(fonts: &[String]) -> Vec<&str> {
    FALLBACKS
        .iter()
        .copied()
        .chain([
            "Consolas",
            "Cascadia Code",
            "Iosevka",
            "IBM Plex Mono",
            "Source Code Pro",
            "DejaVu Sans Mono",
            "Ubuntu Mono",
        ])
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
}
