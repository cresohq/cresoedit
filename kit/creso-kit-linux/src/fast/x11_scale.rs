// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The X11 scale factor from the environment, above all `GDK_SCALE`.
//!
//! A Wayland compositor that leaves XWayland clients unscaled (Hyprland's
//! `xwayland:force_zero_scaling`) shows them in physical pixels and expects
//! each to scale itself. Such sessions state the scale in `GDK_SCALE`, which
//! GTK and so WebKitGTK windows embedded in a GPUI window obey, and often set
//! no `Xft.dpi`. Without either, the scale factor fell back to the monitor's
//! physical DPI: 1.4167 for a 27" 4K monitor the session scales by 2, leaving
//! GPUI content smaller than the GTK content beside it. `Xft.dpi` still wins,
//! so only sessions that would have used that DPI guess change.

use crate::linux::valid_scale_factor;

pub(crate) const SCALE_FACTOR_ENV: &str = "GPUI_X11_SCALE_FACTOR";

/// Where [`SCALE_FACTOR_ENV`] says the scale factor comes from.
#[derive(Debug, PartialEq)]
pub(crate) enum DpiMode {
    Randr,
    Scale(f32),
    NotSet,
}

/// The mode the environment asks for. A value that is none is logged and ignored.
pub(crate) fn dpi_mode() -> DpiMode {
    let Ok(value) = std::env::var(SCALE_FACTOR_ENV) else {
        return DpiMode::NotSet;
    };
    parse_dpi_mode(&value).unwrap_or_else(|| {
        log::error!("`{SCALE_FACTOR_ENV}` must be a positive number or `randr`. Got `{value}`");
        DpiMode::NotSet
    })
}

fn parse_dpi_mode(value: &str) -> Option<DpiMode> {
    if value.is_empty() {
        return Some(DpiMode::NotSet);
    }
    if value.eq_ignore_ascii_case("randr") {
        return Some(DpiMode::Randr);
    }
    let scale = value
        .parse()
        .ok()
        .filter(|scale| valid_scale_factor(*scale))?;
    Some(DpiMode::Scale(scale))
}

/// The scale factor `GDK_SCALE` asks for, if it is set to one.
pub(crate) fn gdk_scale() -> Option<f32> {
    let scale = parse_gdk_scale(&std::env::var("GDK_SCALE").ok()?)?;
    log::info!("Using scale factor from GDK_SCALE: {}", scale);
    Some(scale)
}

/// GDK scales windows by whole numbers only. A value that is not a positive
/// whole number is left to the other sources rather than guessed at.
fn parse_gdk_scale(value: &str) -> Option<f32> {
    match value.trim().parse::<u32>() {
        Ok(scale) if scale > 0 => Some(scale as f32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{DpiMode, parse_dpi_mode, parse_gdk_scale};

    #[test]
    fn a_scale_factor_that_is_none_is_refused() {
        assert_eq!(parse_dpi_mode(""), Some(DpiMode::NotSet));
        assert_eq!(parse_dpi_mode("RandR"), Some(DpiMode::Randr));
        assert_eq!(parse_dpi_mode("1.5"), Some(DpiMode::Scale(1.5)));
        for value in ["0", "-2", "NaN", "inf", "1e-40", "big"] {
            assert_eq!(parse_dpi_mode(value), None, "{value}");
        }
    }

    #[test]
    fn a_whole_gdk_scale_is_the_scale_factor() {
        assert_eq!(parse_gdk_scale("2"), Some(2.0));
        assert_eq!(parse_gdk_scale("1"), Some(1.0));
    }

    #[test]
    fn a_gdk_scale_that_is_not_a_positive_whole_number_is_ignored() {
        assert_eq!(parse_gdk_scale(""), None);
        assert_eq!(parse_gdk_scale("0"), None);
        assert_eq!(parse_gdk_scale("1.5"), None);
        assert_eq!(parse_gdk_scale("-2"), None);
        assert_eq!(parse_gdk_scale("auto"), None);
    }
}
