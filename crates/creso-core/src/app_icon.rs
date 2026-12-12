//! The app icon the user picked in the settings.
//!
//! Every theme can ship its own icon, named after the theme id (`creso-sand`, `creso-espresso`,
//! …). The user either picks one icon for good or lets the icon follow the active theme.

pub mod launcher;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Icon of Creso Sand, the one inside the app bundle and the fallback for themes without one.
pub const DEFAULT_ICON_ID: &str = "creso-sand";
/// The previous `</>` icon, kept for users who prefer it.
pub const LEGACY_ICON_ID: &str = "legacy";
/// Value stored in `config.toml` for "follow the theme".
const FOLLOW_THEME_ID: &str = "theme";

/// Which app icon the Dock (macOS) and the app itself show.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AppIconChoice {
    /// The icon of the active theme, or [`DEFAULT_ICON_ID`] when the theme has none.
    FollowTheme,
    /// One icon regardless of the theme: a theme id or [`LEGACY_ICON_ID`].
    Fixed(String),
}

impl Default for AppIconChoice {
    fn default() -> Self {
        Self::Fixed(DEFAULT_ICON_ID.to_owned())
    }
}

impl AppIconChoice {
    /// Icon id to show for `theme_id`. `has_icon` says whether an icon id exists, so an icon
    /// that was removed (or a theme without its own icon) falls back to [`DEFAULT_ICON_ID`].
    #[must_use]
    pub fn resolve<'a>(&'a self, theme_id: &'a str, has_icon: impl Fn(&str) -> bool) -> &'a str {
        let wanted = match self {
            Self::FollowTheme => theme_id,
            Self::Fixed(id) => id.as_str(),
        };
        if has_icon(wanted) {
            wanted
        } else {
            DEFAULT_ICON_ID
        }
    }

    /// Value stored in `config.toml`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::FollowTheme => FOLLOW_THEME_ID,
            Self::Fixed(id) => id,
        }
    }

    fn from_stored(value: &str) -> Self {
        match value {
            FOLLOW_THEME_ID => Self::FollowTheme,
            "" => Self::default(),
            // Names used by development builds before every theme had its own icon.
            "impasto" => Self::Fixed(DEFAULT_ICON_ID.to_owned()),
            "impasto-espresso" => Self::Fixed("creso-espresso".to_owned()),
            id => Self::Fixed(id.to_owned()),
        }
    }
}

/// Whether `icon_id` is the icon inside the app bundle, so the Dock needs no override.
#[must_use]
pub fn is_bundled(icon_id: &str) -> bool {
    icon_id == DEFAULT_ICON_ID
}

impl Serialize for AppIconChoice {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        ser.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AppIconChoice {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        Ok(Self::from_stored(&String::deserialize(de)?))
    }
}

#[cfg(test)]
mod tests;
