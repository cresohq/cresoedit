//! Sends the desktop's theme colors to the Remote Companion, so the phone can match them.

use std::rc::Rc;
use std::sync::Arc;

use creso_chats_client::protocol::PhoneLook;
use creso_kit::component::{ActiveTheme as _, Colorize as _, Theme, ThemeColor, ThemeConfig};
use creso_kit::{App, Hsla};
use creso_remote::HostThemeDto;
use creso_ui_agents::chats;

use super::RemoteService;

/// Builds the companion's palette from the desktop theme's colors.
///
/// `accent` is the theme's active-tab accent; themes without one use the focus ring color.
pub(crate) fn host_theme_from_colors(
    id: &str,
    name: &str,
    dark: bool,
    colors: &ThemeColor,
    accent: Option<Hsla>,
) -> HostThemeDto {
    let accent = accent.unwrap_or(colors.ring);
    HostThemeDto {
        id: id.to_owned(),
        name: name.to_owned(),
        dark,
        background: colors.sidebar.to_hex(),
        surface: colors.background.to_hex(),
        surface_elevated: colors.muted.to_hex(),
        surface_hover: colors.secondary_hover.to_hex(),
        border: colors.border.to_hex(),
        text: colors.foreground.to_hex(),
        text_muted: colors.muted_foreground.to_hex(),
        accent: accent.to_hex(),
        accent_text: text_on(accent).to_owned(),
        ok: colors.success.to_hex(),
        warn: colors.warning.to_hex(),
        danger: colors.danger.to_hex(),
    }
}

/// Resolves a theme the way the desktop would show it, without applying it.
fn host_theme_from_config(
    id: &str,
    config: &Rc<ThemeConfig>,
    accent: Option<Hsla>,
) -> HostThemeDto {
    let mut theme = Theme::default();
    theme.apply_config(config);
    host_theme_from_colors(
        id,
        &config.name,
        config.mode.is_dark(),
        &theme.colors,
        accent,
    )
}

/// Black or white, whichever reads better on `background`.
fn text_on(background: Hsla) -> &'static str {
    let rgb = background.to_rgb();
    let channel = |c: f32| {
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.0722f32.mul_add(
        channel(rgb.b),
        0.2126f32.mul_add(channel(rgb.r), 0.7152 * channel(rgb.g)),
    );
    // Contrast against white equals contrast against black at luminance ≈ 0.179.
    if luminance > 0.179 {
        "#000000"
    } else {
        "#FFFFFF"
    }
}

impl RemoteService {
    /// Changes how the phones look, when that differs.
    fn change_look(cx: &mut App, change: impl FnOnce(&mut PhoneLook)) {
        let Some(service) = cx.try_global::<Self>() else {
            return;
        };
        let mut look = service.look.clone();
        change(&mut look);
        if look != service.look {
            cx.global_mut::<Self>().look = look;
            chats::about_changed(cx);
        }
    }

    pub(crate) fn sync_host_icon(path: &str, cx: &mut App) {
        Self::change_look(cx, |look| {
            if look.icon != path {
                path.clone_into(&mut look.icon);
            }
        });
    }

    /// Takes over the theme that was just applied.
    pub(crate) fn sync_host_theme(theme_id: &str, cx: &mut App) {
        let accent = crate::app_state::themes(cx).accent(theme_id);
        let theme = cx.theme();
        let theme = host_theme_from_colors(
            theme_id,
            theme.theme_name(),
            theme.is_dark(),
            &theme.colors,
            accent,
        );
        Self::change_look(cx, |look| {
            if look.theme.as_deref() != Some(&theme) {
                look.theme = Some(Arc::new(theme));
            }
        });
    }

    /// Takes over every installed theme, so one can be chosen on the phone. Does nothing while
    /// the Companion is off.
    pub(crate) fn sync_themes(cx: &mut App) {
        if cx
            .try_global::<Self>()
            .is_none_or(|service| !service.config.enabled)
        {
            return;
        }
        let themes: Vec<_> = crate::app_state::themes(cx)
            .matching("")
            .into_iter()
            .map(|(id, scheme)| host_theme_from_config(id, &scheme.config, scheme.accent))
            .collect();
        Self::change_look(cx, |look| {
            if *look.themes != themes {
                look.themes = Arc::new(themes);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use creso_kit::component::ThemeSet;
    use creso_kit::rgb;
    use creso_remote::is_hex_color;

    use super::*;

    #[test]
    fn maps_theme_colors_to_hex() {
        let mut colors = ThemeColor::default();
        colors.sidebar = rgb(0x21_252b).into();
        colors.background = rgb(0x28_2c34).into();
        colors.ring = rgb(0x61_afef).into();
        let theme = host_theme_from_colors("one-dark", "One Dark", true, &colors, None);
        assert_eq!(theme.id, "one-dark");
        assert_eq!(theme.background, "#21252B");
        assert_eq!(theme.surface, "#282C34");
        assert_eq!(theme.accent, "#61AFEF");
        assert!(theme.dark);
        assert!(theme.has_valid_colors());
        assert!(is_hex_color(&theme.accent_text));

        let accented = host_theme_from_colors(
            "one-dark",
            "One Dark",
            true,
            &colors,
            Some(rgb(0x4f_46e5).into()),
        );
        assert_eq!(accented.accent, "#4F46E5");
    }

    #[test]
    fn resolves_a_built_in_theme_file() -> Result<(), serde_json::Error> {
        let set: ThemeSet = serde_json::from_str(include_str!("../../themes/creso-daylight.json"))?;
        let config = set.themes.into_iter().next().map(Rc::new);
        let theme = config.map(|config| host_theme_from_config("creso-daylight", &config, None));
        assert!(
            theme
                .as_ref()
                .is_some_and(|t| !t.dark && t.has_valid_colors())
        );
        assert_eq!(theme.map(|t| t.surface), Some("#FFFFFF".to_owned()));
        Ok(())
    }

    #[test]
    fn accent_text_contrasts_with_accent() {
        assert_eq!(text_on(rgb(0x4f_46e5).into()), "#FFFFFF");
        assert_eq!(text_on(rgb(0x1e_3a5f).into()), "#FFFFFF");
        assert_eq!(text_on(rgb(0x38_bdf8).into()), "#000000");
        assert_eq!(text_on(rgb(0xff_ffff).into()), "#000000");
    }
}
