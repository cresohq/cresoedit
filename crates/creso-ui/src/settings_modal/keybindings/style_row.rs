//! Settings → Keybindings → Shortcut style (Linux only).

use crate::settings_modal::settings_query_matches;

/// Search words that find the row besides its title.
const KEYWORDS: &[&str] = &[
    "shortcut style",
    "ctrl",
    "control",
    "super",
    "cmd",
    "command",
    "modifier",
    "linux",
    "macos",
    "mac",
];

/// Whether the style row is part of the page for this search. macOS has no such setting.
pub(super) fn style_row_visible(query: &str, is_macos: bool) -> bool {
    !is_macos && settings_query_matches(query, KEYWORDS)
}

#[cfg(test)]
mod tests {
    use super::style_row_visible;

    #[test]
    fn the_row_exists_on_linux_only_and_is_found_by_its_keywords() {
        for query in ["", "shortcut", "style", "ctrl", "super", "cmd", "linux"] {
            assert!(style_row_visible(query, false), "{query}");
            assert!(!style_row_visible(query, true), "{query}");
        }
        assert!(!style_row_visible("minimap", false));
    }
}
