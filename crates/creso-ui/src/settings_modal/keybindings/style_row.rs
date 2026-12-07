//! Settings → Keybindings → Shortcut style (Linux only), with the Mac keyboard hint and
//! "Capture desktop shortcuts" below it while the macOS style is chosen.

use creso_core::ShortcutStyle;

use crate::desktop_shortcuts::mac_keyboard_help_visible;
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

/// Search words that find the hint and the capture row.
const MAC_KEYBOARD_KEYWORDS: &[&str] = &[
    "capture desktop shortcuts",
    "desktop",
    "wayland",
    "mac keyboard",
    "swap",
    "alt",
    "option",
    "inhibit",
];

/// What the Shortcut style part of the page shows for a search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StyleSection {
    Hidden,
    /// The style row alone.
    Style,
    /// The style row, the Mac keyboard hint, and the capture row.
    StyleWithMacHelp,
}

/// The Shortcut style part of the page for this search. macOS has no such setting; the hint and
/// the capture row only exist with the macOS style.
pub(super) fn style_section(query: &str, is_macos: bool, style: ShortcutStyle) -> StyleSection {
    if is_macos {
        return StyleSection::Hidden;
    }
    let help = mac_keyboard_help_visible(is_macos, style);
    if settings_query_matches(query, KEYWORDS)
        || (help && settings_query_matches(query, MAC_KEYBOARD_KEYWORDS))
    {
        if help {
            StyleSection::StyleWithMacHelp
        } else {
            StyleSection::Style
        }
    } else {
        StyleSection::Hidden
    }
}

#[cfg(test)]
mod tests {
    use creso_core::ShortcutStyle;

    use super::{StyleSection, style_section};

    #[test]
    fn the_row_exists_on_linux_only_and_is_found_by_its_keywords() {
        for query in ["", "shortcut", "style", "ctrl", "super", "cmd", "linux"] {
            assert_eq!(
                style_section(query, false, ShortcutStyle::Linux),
                StyleSection::Style,
                "{query}"
            );
            for style in [ShortcutStyle::Linux, ShortcutStyle::Macos] {
                assert_eq!(style_section(query, true, style), StyleSection::Hidden);
            }
        }
        assert_eq!(
            style_section("minimap", false, ShortcutStyle::Linux),
            StyleSection::Hidden
        );
    }

    #[test]
    fn the_macos_style_adds_the_hint_and_capture_row_found_by_their_own_words() {
        for query in ["", "super", "capture", "desktop", "wayland", "swap"] {
            assert_eq!(
                style_section(query, false, ShortcutStyle::Macos),
                StyleSection::StyleWithMacHelp,
                "{query}"
            );
        }
        for query in ["capture", "wayland", "swap"] {
            assert_eq!(
                style_section(query, false, ShortcutStyle::Linux),
                StyleSection::Hidden,
                "{query}"
            );
        }
        assert_eq!(
            style_section("minimap", false, ShortcutStyle::Macos),
            StyleSection::Hidden
        );
    }
}
