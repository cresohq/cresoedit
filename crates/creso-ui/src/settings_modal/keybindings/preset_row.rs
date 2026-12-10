//! Settings → Shortcuts → Keymap preset (Default or Emacs).

use crate::settings_modal::settings_query_matches;

/// Search words that find the row besides its title.
const KEYWORDS: &[&str] = &["keymap preset", "preset", "emacs", "default keys"];

/// Whether the Keymap preset row matches the settings search.
pub(super) fn preset_row_visible(query: &str) -> bool {
    settings_query_matches(query, KEYWORDS)
}

#[cfg(test)]
mod tests {
    use super::preset_row_visible;

    #[test]
    fn the_row_is_found_by_its_name_and_by_emacs() {
        assert!(preset_row_visible(""));
        assert!(preset_row_visible("emacs"));
        assert!(preset_row_visible("keymap preset"));
        assert!(!preset_row_visible("zoom"));
    }
}
