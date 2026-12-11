//! SGR (`CSI … m`) encoding of [`CellAttrs`] for the reflow replay.

use std::fmt::Write as _;

use super::CellAttrs;
use crate::snapshot::TerminalColor;

/// Appends an SGR sequence that resets all attributes and then sets `attrs`.
pub(super) fn push(out: &mut String, attrs: CellAttrs) {
    out.push_str("\x1b[0");
    let flags = [
        (attrs.bold, ";1"),
        (attrs.dim, ";2"),
        (attrs.italic, ";3"),
        (attrs.underline, ";4"),
        (attrs.inverse, ";7"),
    ];
    for (on, code) in flags {
        if on {
            out.push_str(code);
        }
    }
    push_color(out, attrs.fg, 30, 90, 38);
    push_color(out, attrs.bg, 40, 100, 48);
    out.push('m');
}

/// Appends `;<code>` for `color`: `base + n` / `bright + n - 8` for the 16 standard
/// colors, `extended;5;n` for the 256-color palette, `extended;2;r;g;b` for truecolor.
fn push_color(out: &mut String, color: TerminalColor, base: u16, bright: u16, extended: u16) {
    // Writing into a `String` cannot fail.
    let _ = match color {
        TerminalColor::Default => Ok(()),
        TerminalColor::Indexed(idx @ 0..=7) => write!(out, ";{}", base + u16::from(idx)),
        TerminalColor::Indexed(idx @ 8..=15) => write!(out, ";{}", bright + u16::from(idx) - 8),
        TerminalColor::Indexed(idx) => write!(out, ";{extended};5;{idx}"),
        TerminalColor::Rgb(r, g, b) => write!(out, ";{extended};2;{r};{g};{b}"),
    };
}

#[cfg(test)]
mod tests {
    use super::{CellAttrs, TerminalColor, push};

    fn encode(attrs: CellAttrs) -> String {
        let mut out = String::new();
        push(&mut out, attrs);
        out
    }

    #[test]
    fn default_attrs_reset_only() {
        assert_eq!(encode(CellAttrs::default()), "\x1b[0m");
    }

    #[test]
    fn flags_and_palette_colors() {
        let attrs = CellAttrs {
            fg: TerminalColor::Indexed(1),
            bg: TerminalColor::Indexed(12),
            bold: true,
            dim: false,
            italic: true,
            underline: true,
            inverse: true,
        };
        assert_eq!(encode(attrs), "\x1b[0;1;3;4;7;31;104m");
    }

    #[test]
    fn extended_and_truecolor() {
        let attrs = CellAttrs {
            fg: TerminalColor::Indexed(200),
            bg: TerminalColor::Rgb(1, 2, 3),
            dim: true,
            ..CellAttrs::default()
        };
        assert_eq!(encode(attrs), "\x1b[0;2;38;5;200;48;2;1;2;3m");
    }
}
