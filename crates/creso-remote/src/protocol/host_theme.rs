//! Colors of the theme the desktop app shows, so the companion can match it.

use serde::{Deserialize, Serialize};

/// The desktop's active color theme, sent in `GET /api/v1/me` and `host_theme_updated`.
///
/// Every color is a CSS hex string (`#RRGGBB` or `#RRGGBBAA`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostThemeDto {
    /// Theme ID in CresoEdit (e.g. `"creso-one-dark"`).
    #[serde(default)]
    pub id: String,
    /// Theme display name (e.g. `"Creso One Dark"`).
    pub name: String,
    /// Whether the theme is dark.
    pub dark: bool,
    /// Page background behind cards and lists.
    pub background: String,
    /// Card and panel background.
    pub surface: String,
    /// Raised elements (inputs, chips, code blocks).
    pub surface_elevated: String,
    /// Hovered and pressed rows.
    pub surface_hover: String,
    /// Dividers and outlines.
    pub border: String,
    /// Regular text.
    pub text: String,
    /// Secondary text.
    pub text_muted: String,
    /// Highlight color (buttons, links, active items).
    pub accent: String,
    /// Text drawn on top of `accent`.
    pub accent_text: String,
    /// Success color.
    pub ok: String,
    /// Warning color.
    pub warn: String,
    /// Error color.
    pub danger: String,
}

/// Response of `GET /api/v1/themes`: every theme installed in CresoEdit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeListResponse {
    /// Themes in the order of the desktop's theme picker.
    pub themes: Vec<HostThemeDto>,
}

/// Returns whether `value` is a `#RRGGBB` or `#RRGGBBAA` hex color.
#[must_use]
pub fn is_hex_color(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        matches!(digits.len(), 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit())
    })
}

impl HostThemeDto {
    /// Returns whether every color field is a valid hex color.
    #[must_use]
    pub fn has_valid_colors(&self) -> bool {
        [
            &self.background,
            &self.surface,
            &self.surface_elevated,
            &self.surface_hover,
            &self.border,
            &self.text,
            &self.text_muted,
            &self.accent,
            &self.accent_text,
            &self.ok,
            &self.warn,
            &self.danger,
        ]
        .into_iter()
        .all(|color| is_hex_color(color))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_need_six_or_eight_digits() {
        assert!(is_hex_color("#282c34"));
        assert!(is_hex_color("#4F46E514"));
        assert!(!is_hex_color("282c34"));
        assert!(!is_hex_color("#fff"));
        assert!(!is_hex_color("#282c3g"));
        assert!(!is_hex_color("#282c34;}"));
    }

    #[test]
    fn one_bad_color_fails_validation() {
        let mut theme = HostThemeDto {
            id: "test".into(),
            name: "Test".into(),
            dark: true,
            background: "#000000".into(),
            surface: "#111111".into(),
            surface_elevated: "#222222".into(),
            surface_hover: "#333333".into(),
            border: "#444444".into(),
            text: "#ffffff".into(),
            text_muted: "#aaaaaa".into(),
            accent: "#38bdf8".into(),
            accent_text: "#000000".into(),
            ok: "#22c55e".into(),
            warn: "#f59e0b".into(),
            danger: "#ef4444".into(),
        };
        assert!(theme.has_valid_colors());
        theme.border = "red".into();
        assert!(!theme.has_valid_colors());
    }
}
