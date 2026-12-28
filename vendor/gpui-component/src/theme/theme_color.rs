use std::{ops::Deref, sync::Arc};

use crate::{ThemeMode, theme::DEFAULT_THEME_COLORS};

use gpui::{Background, Fill, Hsla};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A theme token that keeps a solid representative color and its renderable background.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct ThemeToken {
    pub color: Hsla,
    pub background: Background,
}

impl ThemeToken {
    pub fn new(color: Hsla, background: Background) -> Self {
        Self { color, background }
    }
}

impl Deref for ThemeToken {
    type Target = Hsla;

    fn deref(&self) -> &Self::Target {
        &self.color
    }
}

impl From<Hsla> for ThemeToken {
    fn from(color: Hsla) -> Self {
        Self {
            color,
            background: color.into(),
        }
    }
}

impl From<ThemeToken> for Hsla {
    fn from(token: ThemeToken) -> Self {
        token.color
    }
}

impl From<ThemeToken> for Background {
    fn from(token: ThemeToken) -> Self {
        token.background
    }
}

impl From<ThemeToken> for Fill {
    fn from(token: ThemeToken) -> Self {
        Fill::Color(token.background)
    }
}

/// Theme colors used throughout the UI components.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct ThemeColor {
    /// Used for accents such as hover background on MenuItem, ListItem, etc.
    pub accent: Hsla,
    /// Used for accent text color.
    pub accent_foreground: Hsla,
    /// Default background color.
    pub background: Hsla,
    /// Default border color
    pub border: Hsla,
    /// Default Button background color.
    pub button: Hsla,
    /// Default Button active background color.
    pub button_active: Hsla,
    /// Default Button text color.
    pub button_foreground: Hsla,
    /// Default Button hover background color.
    pub button_hover: Hsla,
    /// Button danger background color, fallback to `danger`.
    pub button_danger: Hsla,
    /// Button danger active background color, fallback to `danger_active`.
    pub button_danger_active: Hsla,
    /// Button danger text color, fallback to `danger_foreground`.
    pub button_danger_foreground: Hsla,
    /// Button danger hover background color, fallback to `danger_hover`.
    pub button_danger_hover: Hsla,
    /// Button info background color, fallback to `info`.
    pub button_info: Hsla,
    /// Button info active background color, fallback to `info_active`.
    pub button_info_active: Hsla,
    /// Button info text color, fallback to `info_foreground`.
    pub button_info_foreground: Hsla,
    /// Button info hover background color, fallback to `info_hover`.
    pub button_info_hover: Hsla,
    /// Button primary background color, fallback to `primary`.
    pub button_primary: Hsla,
    /// Button primary active background color, fallback to `primary_active`.
    pub button_primary_active: Hsla,
    /// Button primary text color, fallback to `primary_foreground`.
    pub button_primary_foreground: Hsla,
    /// Button primary hover background color, fallback to `primary_hover`.
    pub button_primary_hover: Hsla,
    /// Button secondary background color, fallback to `secondary`.
    pub button_secondary: Hsla,
    /// Button secondary active background color, fallback to `secondary_active`.
    pub button_secondary_active: Hsla,
    /// Button secondary text color, fallback to `secondary_foreground`.
    pub button_secondary_foreground: Hsla,
    /// Button secondary hover background color, fallback to `secondary_hover`.
    pub button_secondary_hover: Hsla,
    /// Button success background color, fallback to `success`.
    pub button_success: Hsla,
    /// Button success active background color, fallback to `success_active`.
    pub button_success_active: Hsla,
    /// Button success text color, fallback to `success_foreground`.
    pub button_success_foreground: Hsla,
    /// Button success hover background color, fallback to `success_hover`.
    pub button_success_hover: Hsla,
    /// Button warning background color, fallback to `warning`.
    pub button_warning: Hsla,
    /// Button warning active background color, fallback to `warning_active`.
    pub button_warning_active: Hsla,
    /// Button warning text color, fallback to `warning_foreground`.
    pub button_warning_foreground: Hsla,
    /// Button warning hover background color, fallback to `warning_hover`.
    pub button_warning_hover: Hsla,
    /// Input caret color (Blinking cursor).
    pub caret: Hsla,
    /// Danger background color.
    pub danger: Hsla,
    /// Danger active background color.
    pub danger_active: Hsla,
    /// Danger text color.
    pub danger_foreground: Hsla,
    /// Danger hover background color.
    pub danger_hover: Hsla,
    /// Default text color.
    pub foreground: Hsla,
    /// Info background color.
    pub info: Hsla,
    /// Info active background color.
    pub info_active: Hsla,
    /// Info hover background color.
    pub info_hover: Hsla,
    /// Border color for inputs such as Input, Select, etc.
    pub input: Hsla,
    /// Link text color.
    pub link: Hsla,
    /// Active link text color.
    pub link_active: Hsla,
    /// Hover link text color.
    pub link_hover: Hsla,
    /// Background color for List and ListItem.
    pub list: Hsla,
    /// Background color for active ListItem.
    pub list_active: Hsla,
    /// Background color for List header.
    pub list_head: Hsla,
    /// Hover background color for ListItem.
    pub list_hover: Hsla,
    /// Muted backgrounds such as Skeleton and Switch.
    pub muted: Hsla,
    /// Muted text color, as used in disabled text.
    pub muted_foreground: Hsla,
    /// Background color for Popover.
    pub popover: Hsla,
    /// Text color for Popover.
    pub popover_foreground: Hsla,
    /// Primary background color.
    pub primary: Hsla,
    /// Active primary background color.
    pub primary_active: Hsla,
    /// Primary text color.
    pub primary_foreground: Hsla,
    /// Hover primary background color.
    pub primary_hover: Hsla,
    /// Used for focus ring.
    pub ring: Hsla,
    /// Scrollbar background color.
    pub scrollbar: Hsla,
    /// Scrollbar thumb background color.
    pub scrollbar_thumb: Hsla,
    /// Scrollbar thumb hover background color.
    pub scrollbar_thumb_hover: Hsla,
    /// Secondary background color.
    pub secondary: Hsla,
    /// Active secondary background color.
    pub secondary_active: Hsla,
    /// Secondary text color, used for secondary Button text color or secondary text.
    pub secondary_foreground: Hsla,
    /// Hover secondary background color.
    pub secondary_hover: Hsla,
    /// Input selection background color.
    pub selection: Hsla,
    /// Sidebar background color.
    pub sidebar: Hsla,
    /// Sidebar accent background color.
    pub sidebar_accent: Hsla,
    /// Sidebar accent text color.
    pub sidebar_accent_foreground: Hsla,
    /// Slider bar background color.
    pub slider_bar: Hsla,
    /// Slider thumb background color.
    pub slider_thumb: Hsla,
    /// Success background color.
    pub success: Hsla,
    /// Success hover background color.
    pub success_hover: Hsla,
    /// Success active background color.
    pub success_active: Hsla,
    /// Switch background color.
    pub switch: Hsla,
    /// Switch thumb background color.
    pub switch_thumb: Hsla,
    /// Tab background color.
    pub tab: Hsla,
    /// Tab active background color.
    pub tab_active: Hsla,
    /// Tab active text color.
    pub tab_active_foreground: Hsla,
    /// TabBar background color.
    pub tab_bar: Hsla,
    /// Tab text color.
    pub tab_foreground: Hsla,
    /// Table background color.
    pub table: Hsla,
    /// Table head background color.
    pub table_head: Hsla,
    /// Table head text color.
    pub table_head_foreground: Hsla,
    /// Table item hover background color.
    pub table_hover: Hsla,
    /// TitleBar background color, use for Window title bar.
    pub title_bar: Hsla,
    /// StatusBar background color, use for the bottom status bar.
    pub status_bar: Hsla,
    /// Warning background color.
    pub warning: Hsla,
    /// Warning active background color.
    pub warning_active: Hsla,
    /// Warning hover background color.
    pub warning_hover: Hsla,
    /// Overlay background color.
    pub overlay: Hsla,
    /// Window border color.
    ///
    /// # Platform specific:
    ///
    /// This is only works on Linux, other platforms we can't change the window border color.
    pub window_border: Hsla,

    /// The base red color.
    pub red: Hsla,
    /// The base red light color.
    pub red_light: Hsla,
    /// The base green color.
    pub green: Hsla,
    /// The base green light color.
    pub green_light: Hsla,
    /// The base blue color.
    pub blue: Hsla,
    /// The base blue light color.
    pub blue_light: Hsla,
    /// The base yellow color.
    pub yellow: Hsla,
    /// The base yellow light color.
    pub yellow_light: Hsla,
    /// The base magenta color.
    pub magenta: Hsla,
    /// The base cyan color.
    pub cyan: Hsla,
    /// The base cyan light color.
    pub cyan_light: Hsla,
}

macro_rules! define_theme_tokens {
    ($($field:ident),+ $(,)?) => {
        /// Legacy resolved tokens retained for compatibility with existing
        /// `gpui-component` themes and components.
        ///
        /// This type intentionally includes component-specific fields such as
        /// `button_primary`, `tab_active`, and `table_hover`. New application-owned
        /// components should use [`gpui_base::SemanticThemeTokens`] instead. The
        /// legacy fields remain public so existing theme files and direct field
        /// access continue to work unchanged.
        #[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
        pub struct ThemeTokens {
            $(pub $field: ThemeToken,)+
        }

        impl ThemeTokens {
            /// Brings the tokens and `colors` back to one value per field after
            /// an edit, given the two as they were before it.
            ///
            /// A field edited on `colors` wins: when its token no longer names
            /// that color, the token becomes that solid color, dropping any
            /// gradient it carried — the caller asked for the solid color. A
            /// field edited only on the tokens writes its solid color back to
            /// `colors`. A field the edit set on both sides to one color, as
            /// applying a theme config does, keeps its token, so a gradient
            /// from a theme file survives; so does an untouched field.
            pub(crate) fn reconcile(
                &mut self,
                colors: &mut ThemeColor,
                colors_before: &ThemeColor,
                tokens_before: &ThemeTokens,
            ) {
                $(
                    if colors.$field != colors_before.$field {
                        if self.$field.color != colors.$field {
                            self.$field = colors.$field.into();
                        }
                    } else if self.$field != tokens_before.$field {
                        colors.$field = self.$field.color;
                    }
                )+
            }
        }

        impl From<ThemeColor> for ThemeTokens {
            fn from(colors: ThemeColor) -> Self {
                Self {
                    $($field: colors.$field.into(),)+
                }
            }
        }

        impl From<&ThemeColor> for ThemeTokens {
            fn from(colors: &ThemeColor) -> Self {
                Self::from(*colors)
            }
        }
    };
}

define_theme_tokens! {
    accent,
    accent_foreground,
    background,
    border,
    button,
    button_active,
    button_foreground,
    button_hover,
    button_danger,
    button_danger_active,
    button_danger_foreground,
    button_danger_hover,
    button_info,
    button_info_active,
    button_info_foreground,
    button_info_hover,
    button_primary,
    button_primary_active,
    button_primary_foreground,
    button_primary_hover,
    button_secondary,
    button_secondary_active,
    button_secondary_foreground,
    button_secondary_hover,
    button_success,
    button_success_active,
    button_success_foreground,
    button_success_hover,
    button_warning,
    button_warning_active,
    button_warning_foreground,
    button_warning_hover,
    caret,
    danger,
    danger_active,
    danger_foreground,
    danger_hover,
    foreground,
    info,
    info_active,
    info_hover,
    input,
    link,
    link_active,
    link_hover,
    list,
    list_active,
    list_head,
    list_hover,
    muted,
    muted_foreground,
    popover,
    popover_foreground,
    primary,
    primary_active,
    primary_foreground,
    primary_hover,
    ring,
    scrollbar,
    scrollbar_thumb,
    scrollbar_thumb_hover,
    secondary,
    secondary_active,
    secondary_foreground,
    secondary_hover,
    selection,
    sidebar,
    sidebar_accent,
    sidebar_accent_foreground,
    slider_bar,
    slider_thumb,
    success,
    success_hover,
    success_active,
    switch,
    switch_thumb,
    tab,
    tab_active,
    tab_active_foreground,
    tab_bar,
    tab_foreground,
    table,
    table_head,
    table_head_foreground,
    table_hover,
    title_bar,
    status_bar,
    warning,
    warning_active,
    warning_hover,
    overlay,
    window_border,
    red,
    red_light,
    green,
    green_light,
    blue,
    blue_light,
    yellow,
    yellow_light,
    magenta,
    cyan,
    cyan_light,
}

impl ThemeColor {
    /// Get the default light theme colors.
    pub fn light() -> Arc<Self> {
        DEFAULT_THEME_COLORS[&ThemeMode::Light].0.clone()
    }

    /// Get the default dark theme colors.
    pub fn dark() -> Arc<Self> {
        DEFAULT_THEME_COLORS[&ThemeMode::Dark].0.clone()
    }
}
