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
    let accent = phone_accent(colors, accent.unwrap_or(colors.ring));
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

fn phone_accent(colors: &ThemeColor, preferred: Hsla) -> Hsla {
    let background = luminance(colors.sidebar);
    let surface = luminance(colors.background);
    let score = |color| {
        let value = luminance(color);
        contrast(value, background).min(contrast(value, surface))
    };
    for mut color in [preferred, colors.caret, colors.foreground] {
        color.a = 1.0;
        if score(color) >= 3.0 {
            return color;
        }
    }

    // Opposite light and dark surfaces can need a middle gray. Some pairs
    // admit no 3:1 solution, so maximize the weaker of the two contrasts.
    let mut best = creso_kit::rgb(0).into();
    let mut highest = score(best);
    for byte in 1..=255 {
        let gray = creso_kit::rgb(byte * 0x01_0101).into();
        let ratio = score(gray);
        if ratio > highest {
            best = gray;
            highest = ratio;
        }
    }
    let low = background.min(surface);
    let high = background.max(surface);
    if highest < 3.0 && contrast(low, high) >= 9.0 {
        // The interval between the two 3:1 thresholds can land between
        // adjacent grays. For each green, increasing red only lowers the
        // blue needed to reach the lower threshold.
        let channels = (0..=255)
            .map(|byte| (byte, linear(f32::from(byte) / 255.0)))
            .collect::<Vec<(u8, f32)>>();
        for &(g, green) in &channels {
            let mut blues = channels.iter().rev().peekable();
            for &(r, red) in &channels {
                let base = 0.2126f32.mul_add(red, 0.7152 * green);
                while let Some(&&(b, blue)) = blues.peek() {
                    let value = 0.0722f32.mul_add(blue, base);
                    if value < low || contrast(value, low) < 3.0 {
                        break;
                    }
                    if value <= high && contrast(value, high) >= 3.0 {
                        return creso_kit::rgb(u32::from_be_bytes([0, r, g, b])).into();
                    }
                    blues.next();
                }
            }
        }
    }
    best
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(color: Hsla) -> f32 {
    let rgb = color.to_rgb();
    // Match the eight-bit channels sent by to_hex.
    let channel = |c: f32| linear((c * 255.0).round() / 255.0);
    0.0722f32.mul_add(
        channel(rgb.b),
        0.2126f32.mul_add(channel(rgb.r), 0.7152 * channel(rgb.g)),
    )
}

/// Black or white, whichever reads better on `background`.
fn text_on(background: Hsla) -> &'static str {
    // Contrast against white equals contrast against black at luminance ≈ 0.179.
    if luminance(background) > 0.179 {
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
        let Some(service) = cx.try_global::<Self>() else {
            return;
        };
        if !service.config.enabled {
            if service.pending_theme.as_deref() != Some(theme_id) {
                cx.global_mut::<Self>().pending_theme = Some(theme_id.to_owned());
            }
            return;
        }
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
mod tests;
