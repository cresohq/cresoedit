// Modified for creso-kit; see kit/ORIGIN.md.
//! Semantic design tokens shared by application-owned components.
//!
//! These tokens describe visual roles and scales. They intentionally do not
//! contain component names such as `button`, `table`, or `sidebar`.

use gpui::{Hsla, Pixels, SharedString, hsla, px, rgba};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SemanticThemeTokens {
    pub colors: ColorTokens,
    pub radius: RadiusTokens,
    pub typography: TypographyTokens,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ColorTokens {
    pub background: Hsla,
    pub foreground: Hsla,
    pub surface: Hsla,
    pub primary: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub destructive: Hsla,
    pub border: Hsla,
    pub ring: Hsla,
    /// Background painted behind selected text.
    ///
    /// Selection quads are painted under the glyphs, so this is a translucent
    /// wash that leaves the text legible. It carries a serde default so
    /// palettes written before the token existed still load.
    #[serde(default = "ColorTokens::default_selection")]
    pub selection: Hsla,
}

impl Default for ColorTokens {
    fn default() -> Self {
        Self::light()
    }
}

impl ColorTokens {
    /// Default light palette, aligned with gpui-component's Default Light theme.
    pub fn light() -> Self {
        Self {
            background: hsla(0., 0., 1., 1.),
            foreground: hsla(0., 0., 0.039, 1.),
            surface: hsla(0., 0., 1., 1.),
            primary: hsla(0., 0., 0.09, 1.),
            muted_foreground: hsla(0., 0., 0.451, 1.),
            accent: hsla(0., 0., 0.961, 1.),
            destructive: hsla(0., 0.842, 0.602, 1.),
            border: hsla(0., 0., 0.898, 1.),
            ring: hsla(0., 0., 0.639, 1.),
            selection: Hsla::from(rgba(0x55a0fc4d)),
        }
    }

    /// Default dark palette, aligned with gpui-component's Default Dark theme.
    #[cfg(any(test, feature = "test-support"))]
    pub fn dark() -> Self {
        Self {
            background: hsla(0., 0., 0.039, 1.),
            foreground: hsla(0., 0., 0.98, 1.),
            surface: hsla(0., 0., 0.039, 1.),
            primary: hsla(0., 0., 0.98, 1.),
            muted_foreground: hsla(0., 0., 0.639, 1.),
            accent: hsla(0., 0., 0.149, 1.),
            destructive: hsla(0., 0.906, 0.708, 1.),
            border: hsla(0., 0., 0.149, 1.),
            ring: hsla(0., 0., 0.451, 1.),
            selection: Hsla::from(rgba(0x1d4ed84d)),
        }
    }

    /// The selection color a palette falls back to when it predates the token.
    fn default_selection() -> Hsla {
        Self::light().selection
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RadiusTokens {
    pub sm: Pixels,
    pub md: Pixels,
}

impl Default for RadiusTokens {
    fn default() -> Self {
        Self {
            sm: px(3.),
            md: px(6.),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TextStyleToken {
    pub size: Pixels,
}

impl Default for TextStyleToken {
    /// The body text style, matching [`TypographyTokens::md`].
    fn default() -> Self {
        text_style(16.)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TypographyTokens {
    pub sans: SharedString,
    pub mono: SharedString,
    pub xs: TextStyleToken,
    pub md: TextStyleToken,
    pub mono_md: TextStyleToken,
}

impl Default for TypographyTokens {
    fn default() -> Self {
        Self {
            sans: ".SystemUIFont".into(),
            mono: default_mono_font_family(),
            xs: text_style(12.),
            md: text_style(16.),
            mono_md: text_style(13.),
        }
    }
}

fn text_style(size: f32) -> TextStyleToken {
    TextStyleToken { size: px(size) }
}

fn default_mono_font_family() -> SharedString {
    if cfg!(target_os = "macos") {
        "Menlo".into()
    } else if cfg!(target_os = "windows") {
        "Consolas".into()
    } else {
        "DejaVu Sans Mono".into()
    }
}

#[cfg(test)]
mod tests {
    use super::ColorTokens;

    #[test]
    fn default_colors_are_the_light_palette_and_both_palettes_are_readable() {
        let light = ColorTokens::light();
        let dark = ColorTokens::dark();

        assert_eq!(ColorTokens::default(), light);
        assert_eq!(light.background.l, 1.);
        assert!(light.foreground.l < light.background.l);
        assert!(dark.background.l < dark.foreground.l);
        assert_eq!(light.primary.a, 1.);
        assert_eq!(dark.primary.a, 1.);
    }
}
