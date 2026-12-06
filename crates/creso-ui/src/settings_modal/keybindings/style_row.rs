//! Settings → Keybindings → Shortcut style (Linux only).

use creso_core::ShortcutStyle;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

use crate::settings_modal::settings_query_matches;
use crate::workspace::CresoWorkspace;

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

impl CresoWorkspace {
    /// The choice between Ctrl shortcuts and the macOS layout on the Super key, or `None` when
    /// the platform or the search hides it.
    pub(super) fn render_shortcut_style_row(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        if !style_row_visible(query, cfg!(target_os = "macos")) {
            return None;
        }
        let current = self.config.shortcut_style;
        let pill = |id, style: ShortcutStyle| {
            Self::render_pill_choice(
                id,
                style.display_name(),
                current == style,
                cx,
                move |this, _, cx| this.set_shortcut_style(style, cx),
            )
        };
        Some(
            self.render_setting_row(
                "Shortcut style",
                "Use the usual Linux shortcuts on Ctrl, or the macOS layout with the Super key in place of Cmd",
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(pill("settings-shortcut-style-linux", ShortcutStyle::Linux))
                    .child(pill("settings-shortcut-style-macos", ShortcutStyle::Macos)),
                cx,
            ),
        )
    }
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
