//! Settings → Shortcuts → Keymap preset (Default or Emacs).

use creso_core::KeymapPreset;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

use crate::settings_modal::settings_query_matches;
use crate::workspace::CresoWorkspace;

/// Search words that find the row besides its title.
const KEYWORDS: &[&str] = &["keymap preset", "preset", "emacs", "default keys"];

/// Whether the Keymap preset row matches the settings search.
pub(super) fn preset_row_visible(query: &str) -> bool {
    settings_query_matches(query, KEYWORDS)
}

impl CresoWorkspace {
    /// The Keymap preset choice, or `None` when the search hides it.
    pub(super) fn render_keymap_preset_row(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        if !preset_row_visible(query) {
            return None;
        }
        let current = self.config.keymap_preset;
        let pill = |id, preset: KeymapPreset| {
            Self::render_pill_choice(
                id,
                preset.display_name(),
                current == preset,
                cx,
                move |this, _, cx| this.set_keymap_preset(preset, cx),
            )
        };
        Some(self.render_setting_row(
            "Keymap preset",
            "Emacs adds C-f, C-b, C-n, C-p, M-f, M-b, C-a, C-e, C-v, M-v, M-<, M->, C-k, C-x C-s, \
             C-x o, and M-x. Your own key changes stay when you switch.",
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(pill("settings-keymap-preset-default", KeymapPreset::Default))
                .child(pill("settings-keymap-preset-emacs", KeymapPreset::Emacs)),
            cx,
        ))
    }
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
