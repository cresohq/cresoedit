//! Detect CSS-like color literals (`#hex`, `rgb`/`rgba`, `hsl`/`hsla`) in arbitrary text.

use std::ops::Range;

use num_traits::ToPrimitive as _;

/// How a detected color was written, so edits can preserve the original style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorFormat {
    /// `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA`.
    Hex(HexFormat),
    /// `rgb(...)` or `rgba(...)`.
    Rgb {
        /// Whether the source used the `rgba` form / alpha channel.
        alpha: bool,
    },
    /// `hsl(...)` or `hsla(...)`.
    Hsl {
        /// Whether the source used the `hsla` form / alpha channel.
        alpha: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HexFormat {
    shorthand: bool,
    alpha: bool,
    uppercase: bool,
}

/// A single color literal found in a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ColorLiteral {
    /// Half-open UTF-8 byte range of the literal in the source text.
    pub range: Range<usize>,
    /// Red channel 0–255.
    pub red: u8,
    /// Green channel 0–255.
    pub green: u8,
    /// Blue channel 0–255.
    pub blue: u8,
    /// Alpha channel 0–255 (`255` = opaque).
    pub alpha: u8,
    /// Original notation, used when rewriting the literal.
    pub format: ColorFormat,
}

impl ColorLiteral {
    /// Rewrites this literal for a new RGBA color, preserving the original format style.
    #[must_use]
    pub(crate) fn format_color(&self, red: u8, green: u8, blue: u8, alpha: u8) -> String {
        match self.format {
            ColorFormat::Hex(format) => format.rewrite([red, green, blue, alpha]),
            ColorFormat::Rgb { alpha: had_alpha } => {
                if had_alpha || alpha < 255 {
                    format!(
                        "rgba({}, {}, {}, {})",
                        red,
                        green,
                        blue,
                        format_alpha_css(alpha)
                    )
                } else {
                    format!("rgb({red}, {green}, {blue})")
                }
            }
            ColorFormat::Hsl { alpha: had_alpha } => {
                let (hue, sat, light) = rgb_to_hsl(red, green, blue);
                if had_alpha || alpha < 255 {
                    format!(
                        "hsla({hue:.0}, {sat:.0}%, {light:.0}%, {})",
                        format_alpha_css(alpha)
                    )
                } else {
                    format!("hsl({hue:.0}, {sat:.0}%, {light:.0}%)")
                }
            }
        }
    }
}

/// Finds all color literals in `text` (non-overlapping, left-to-right).
#[must_use]
pub(crate) fn find_color_literals(text: &str) -> Vec<ColorLiteral> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if let Some(lit) = try_hex_at(text, bytes, index).or_else(|| try_fn_at(text, bytes, index))
        {
            index = lit.range.end;
            out.push(lit);
        } else {
            index += 1;
        }
    }
    out
}

fn try_hex_at(text: &str, bytes: &[u8], start: usize) -> Option<ColorLiteral> {
    if *bytes.get(start)? != b'#' {
        return None;
    }
    let mut hex_len = 0usize;
    while let Some(&byte) = bytes.get(start + 1 + hex_len) {
        if !byte.is_ascii_hexdigit() {
            break;
        }
        hex_len += 1;
        if hex_len > 8 {
            break;
        }
    }
    let take = [8usize, 6, 4, 3]
        .into_iter()
        .find(|&n| n <= hex_len && boundary_ok(bytes, start + 1 + n))?;
    let end = start + 1 + take;
    let raw = text.get(start + 1..end)?;
    let (red, green, blue, alpha) = parse_hex_digits(raw)?;
    let uppercase = raw.bytes().any(|byte| byte.is_ascii_uppercase());
    Some(ColorLiteral {
        range: start..end,
        red,
        green,
        blue,
        alpha,
        format: ColorFormat::Hex(HexFormat {
            shorthand: take == 3 || take == 4,
            alpha: take == 4 || take == 8,
            uppercase,
        }),
    })
}

fn try_fn_at(text: &str, bytes: &[u8], start: usize) -> Option<ColorLiteral> {
    let rest = text.get(start..)?;
    let lower = rest.get(..12).unwrap_or(rest).to_ascii_lowercase();
    let (name, alpha_name) = if lower.starts_with("rgba") {
        ("rgba", true)
    } else if lower.starts_with("hsla") {
        ("hsla", true)
    } else if lower.starts_with("rgb") {
        ("rgb", false)
    } else if lower.starts_with("hsl") {
        ("hsl", false)
    } else {
        return None;
    };
    if start > 0 {
        let prev = *bytes.get(start.checked_sub(1)?)?;
        if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-' {
            return None;
        }
    }
    let after_name = start + name.len();
    let open = skip_ws(bytes, after_name);
    if *bytes.get(open)? != b'(' {
        return None;
    }
    let close = find_closing_paren(bytes, open)?;
    if !boundary_ok(bytes, close + 1) {
        return None;
    }
    let inner = text.get(open + 1..close)?.trim();
    let (red, green, blue, alpha) = if name.starts_with("hsl") {
        parse_hsl_args(inner, alpha_name)?
    } else {
        parse_rgb_args(inner, alpha_name)?
    };
    Some(ColorLiteral {
        range: start..close + 1,
        red,
        green,
        blue,
        alpha,
        format: if name.starts_with("hsl") {
            ColorFormat::Hsl {
                alpha: alpha_name || alpha < 255,
            }
        } else {
            ColorFormat::Rgb {
                alpha: alpha_name || alpha < 255,
            }
        },
    })
}

fn boundary_ok(bytes: &[u8], end: usize) -> bool {
    bytes
        .get(end)
        .is_none_or(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'_'))
}

fn skip_ws(bytes: &[u8], mut index: usize) -> usize {
    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
        index += 1;
    }
    index
}

fn find_closing_paren(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (idx, &byte) in bytes.iter().enumerate().skip(open) {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            b'\n' | b'\r' => return None,
            _ => {}
        }
        if idx > open + 64 {
            return None;
        }
    }
    None
}

fn parse_hex_digits(raw: &str) -> Option<(u8, u8, u8, u8)> {
    let expand = |index: usize| {
        let byte = raw.as_bytes().get(index).copied()?;
        let nibble = hex_val(byte)?;
        Some(nibble * 0x11)
    };
    let pair = |index: usize| {
        let hi = hex_val(*raw.as_bytes().get(index)?)?;
        let lo = hex_val(*raw.as_bytes().get(index + 1)?)?;
        Some((hi << 4) | lo)
    };
    match raw.len() {
        3 => Some((expand(0)?, expand(1)?, expand(2)?, 255)),
        4 => Some((expand(0)?, expand(1)?, expand(2)?, expand(3)?)),
        6 => Some((pair(0)?, pair(2)?, pair(4)?, 255)),
        8 => Some((pair(0)?, pair(2)?, pair(4)?, pair(6)?)),
        _ => None,
    }
}

const fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_rgb_args(inner: &str, expect_alpha: bool) -> Option<(u8, u8, u8, u8)> {
    let parts = split_color_args(inner);
    if expect_alpha {
        if parts.len() != 4 {
            return None;
        }
    } else if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let red = parse_rgb_channel(parts.first()?)?;
    let green = parse_rgb_channel(parts.get(1)?)?;
    let blue = parse_rgb_channel(parts.get(2)?)?;
    let alpha = match parts.get(3) {
        Some(value) => parse_alpha_channel(value)?,
        None => 255,
    };
    Some((red, green, blue, alpha))
}

fn parse_hsl_args(inner: &str, expect_alpha: bool) -> Option<(u8, u8, u8, u8)> {
    let parts = split_color_args(inner);
    if expect_alpha {
        if parts.len() != 4 {
            return None;
        }
    } else if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let hue = parse_hue(parts.first()?)?;
    let sat = parse_percent(parts.get(1)?)?;
    let light = parse_percent(parts.get(2)?)?;
    let alpha = match parts.get(3) {
        Some(value) => parse_alpha_channel(value)?,
        None => 255,
    };
    let (red, green, blue) = hsl_to_rgb(hue, sat, light);
    Some((red, green, blue, alpha))
}

fn split_color_args(inner: &str) -> Vec<&str> {
    if inner.contains(',') {
        inner
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect()
    } else if let Some((rgb, alpha)) = inner.split_once('/') {
        let mut parts: Vec<&str> = rgb.split_whitespace().collect();
        parts.push(alpha.trim());
        parts
    } else {
        inner.split_whitespace().collect()
    }
}

fn channel_from_f32(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0).to_u8().unwrap_or(0)
}

fn parse_rgb_channel(raw: &str) -> Option<u8> {
    let raw = raw.trim();
    if let Some(pct) = raw.strip_suffix('%') {
        let value: f32 = pct.trim().parse().ok()?;
        if !(0.0..=100.0).contains(&value) {
            return None;
        }
        return Some(channel_from_f32((value / 100.0) * 255.0));
    }
    let value: f32 = raw.parse().ok()?;
    if !(0.0..=255.0).contains(&value) {
        return None;
    }
    Some(channel_from_f32(value))
}

fn parse_alpha_channel(raw: &str) -> Option<u8> {
    let raw = raw.trim();
    if let Some(pct) = raw.strip_suffix('%') {
        let value: f32 = pct.trim().parse().ok()?;
        if !(0.0..=100.0).contains(&value) {
            return None;
        }
        return Some(channel_from_f32((value / 100.0) * 255.0));
    }
    let value: f32 = raw.parse().ok()?;
    if !(0.0..=1.0).contains(&value) {
        // Also accept 0–255 alpha used by some JSON themes.
        if (0.0..=255.0).contains(&value) && !raw.contains('.') {
            return Some(channel_from_f32(value));
        }
        return None;
    }
    Some(channel_from_f32(value * 255.0))
}

fn parse_hue(raw: &str) -> Option<f32> {
    let raw = raw.trim().trim_end_matches("deg");
    let value: f32 = raw.parse().ok()?;
    Some(value.rem_euclid(360.0))
}

fn parse_percent(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    let raw = trimmed.strip_suffix('%').unwrap_or(trimmed);
    let value: f32 = raw.parse().ok()?;
    if !(0.0..=100.0).contains(&value) {
        return None;
    }
    Some(value)
}

impl HexFormat {
    fn rewrite(self, [red, green, blue, alpha]: [u8; 4]) -> String {
        let with_alpha = self.alpha || alpha < 255;
        let can_short = self.shorthand
            && red.is_multiple_of(0x11)
            && green.is_multiple_of(0x11)
            && blue.is_multiple_of(0x11)
            && (!with_alpha || alpha.is_multiple_of(0x11));
        let color = match (can_short, with_alpha) {
            (true, true) => {
                format!(
                    "#{:x}{:x}{:x}{:x}",
                    red / 0x11,
                    green / 0x11,
                    blue / 0x11,
                    alpha / 0x11
                )
            }
            (true, false) => format!("#{:x}{:x}{:x}", red / 0x11, green / 0x11, blue / 0x11),
            (false, true) => format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}"),
            (false, false) => format!("#{red:02x}{green:02x}{blue:02x}"),
        };
        if self.uppercase {
            color.to_ascii_uppercase()
        } else {
            color
        }
    }
}

fn format_alpha_css(alpha: u8) -> String {
    if alpha == 255 {
        return "1".into();
    }
    if alpha == 0 {
        return "0".into();
    }
    let value = f64::from(alpha) / 255.0;
    let rounded = (value * 1000.0).round() / 1000.0;
    let text = format!("{rounded}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn rgb_to_hsl(red: u8, green: u8, blue: u8) -> (f32, f32, f32) {
    let red = f32::from(red) / 255.0;
    let green = f32::from(green) / 255.0;
    let blue = f32::from(blue) / 255.0;
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let light = f32::midpoint(max, min);
    if (max - min).abs() < f32::EPSILON {
        return (0.0, 0.0, light * 100.0);
    }
    let delta = max - min;
    let sat = if light > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let mut hue = if (max - red).abs() < f32::EPSILON {
        let mut value = (green - blue) / delta;
        if green < blue {
            value += 6.0;
        }
        value
    } else if (max - green).abs() < f32::EPSILON {
        (blue - red) / delta + 2.0
    } else {
        (red - green) / delta + 4.0
    };
    hue /= 6.0;
    (hue * 360.0, sat * 100.0, light * 100.0)
}

fn hsl_to_rgb(hue: f32, sat: f32, light: f32) -> (u8, u8, u8) {
    let sat = sat / 100.0;
    let light = light / 100.0;
    let chroma = (1.0 - (2.0f32.mul_add(light, -1.0)).abs()) * sat;
    let hue_prime = hue / 60.0;
    let secondary = chroma * (1.0 - (hue_prime.rem_euclid(2.0) - 1.0).abs());
    let sector = hue_prime.floor();
    let (primary_r, primary_g, primary_b) = if (0.0..1.0).contains(&sector) {
        (chroma, secondary, 0.0)
    } else if (1.0..2.0).contains(&sector) {
        (secondary, chroma, 0.0)
    } else if (2.0..3.0).contains(&sector) {
        (0.0, chroma, secondary)
    } else if (3.0..4.0).contains(&sector) {
        (0.0, secondary, chroma)
    } else if (4.0..5.0).contains(&sector) {
        (secondary, 0.0, chroma)
    } else {
        (chroma, 0.0, secondary)
    };
    let match_light = light - chroma / 2.0;
    (
        channel_from_f32((primary_r + match_light) * 255.0),
        channel_from_f32((primary_g + match_light) * 255.0),
        channel_from_f32((primary_b + match_light) * 255.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_hex_variants() -> Result<(), String> {
        let hits = find_color_literals(r##"a: "#f00", b: "#ff0000", c: "#00ff00aa""##);
        assert_eq!(hits.len(), 3);
        let first = hits.first().ok_or("missing first")?;
        assert_eq!(
            (first.red, first.green, first.blue, first.alpha),
            (255, 0, 0, 255)
        );
        let second = hits.get(1).ok_or("missing second")?;
        assert_eq!((second.red, second.green, second.blue), (255, 0, 0));
        let third = hits.get(2).ok_or("missing third")?;
        assert_eq!(third.alpha, 0xaa);
        Ok(())
    }

    #[test]
    fn rejects_define_false_positive() {
        assert_eq!(find_color_literals("#define FOO").len(), 0);
        assert_eq!(find_color_literals("call(#abcdef0)").len(), 0);
    }

    #[test]
    fn finds_rgb_and_hsl() -> Result<(), String> {
        let hits = find_color_literals("rgb(255, 0, 0) rgba(0,128,255,0.5) hsl(120, 100%, 50%)");
        assert_eq!(hits.len(), 3);
        let first = hits.first().ok_or("missing first")?;
        assert_eq!((first.red, first.green, first.blue), (255, 0, 0));
        let second = hits.get(1).ok_or("missing second")?;
        assert_eq!(second.alpha, 128);
        let third = hits.get(2).ok_or("missing third")?;
        assert_eq!((third.red, third.green, third.blue), (0, 255, 0));
        Ok(())
    }

    #[test]
    fn format_preserves_style() -> Result<(), String> {
        let lit = find_color_literals("#F00")
            .into_iter()
            .next()
            .ok_or("missing hex")?;
        assert_eq!(lit.format_color(0, 255, 0, 255), "#0F0");
        let lit = find_color_literals("rgba(1, 2, 3, 0.5)")
            .into_iter()
            .next()
            .ok_or("missing rgba")?;
        assert_eq!(lit.format_color(10, 20, 30, 128), "rgba(10, 20, 30, 0.502)");
        Ok(())
    }

    #[test]
    fn byte_conversion_rounds_and_saturates() {
        for (value, expected) in [
            (f32::NEG_INFINITY, 0),
            (-1.0, 0),
            (12.49, 12),
            (12.5, 13),
            (255.5, 255),
            (f32::INFINITY, 255),
            (f32::NAN, 0),
        ] {
            assert_eq!(channel_from_f32(value), expected);
        }
    }

    #[test]
    fn hex_rewrite_keeps_alpha_and_expands_shorthand_for_non_repeated_bytes()
    -> Result<(), &'static str> {
        let hits = find_color_literals("#A0F #a0f8 #aabbcc");
        let [upper, with_alpha, long] = hits.as_slice() else {
            return Err("expected three hex colors");
        };
        assert_eq!(upper.format_color(0xaa, 0, 0xff, 0x88), "#A0F8");
        assert_eq!(upper.format_color(0xaa, 0, 0xfe, 0x88), "#AA00FE88");
        assert_eq!(with_alpha.format_color(0xaa, 0, 0xff, 255), "#a0ff");
        assert_eq!(long.format_color(0xaa, 0, 0xff, 255), "#aa00ff");
        Ok(())
    }

    #[test]
    fn modern_space_separated_rgb() -> Result<(), String> {
        let hits = find_color_literals("rgb(255 0 0 / 50%)");
        assert_eq!(hits.len(), 1);
        let first = hits.first().ok_or("missing first")?;
        assert_eq!(
            (first.red, first.green, first.blue, first.alpha),
            (255, 0, 0, 128)
        );
        Ok(())
    }
}
