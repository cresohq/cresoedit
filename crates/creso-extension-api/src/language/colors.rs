//! Color decorations from language tools (capability [`COLORS_CAPABILITY`]).
//!
//! A `[[language_tools]]` entry declares `colors = true`. The host opens a file with such a
//! tool only while the user's color allowlist (Settings → Editor) allows its file type, draws
//! a swatch before every reported color in the visible lines and opens a color picker when the
//! user clicks one.
//!
//! - Reports ([`super::Report`]) carry `colors`: every color literal of the document at the
//!   request's revision, replacing the earlier ones. Until a newer report arrives, edits move
//!   the colors along with the text and drop colors whose text was edited.
//! - [`super::method::FORMAT_COLOR`] with [`FormatColorParams`]: the user picked a new color for
//!   a literal. Answer with `null` (the literal is not recognized) or a [`FormattedColor`] in the
//!   literal's own notation. The host replaces the literal as one undo step, and only while the
//!   text is still at the revision of the request.
//!
//! A color tool's reports should leave `diagnostics` out: the host ignores problems from color
//! tools. Declare a separate tool for problems.

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// Optional capability: the tool reports colors and answers [`super::method::FORMAT_COLOR`].
pub const COLORS_CAPABILITY: &str = "language.colors";
/// Most colors in one report.
pub const MAX_COLORS: usize = 8_192;
/// Longest color literal, and longest formatted color, in bytes.
pub const MAX_COLOR_LITERAL: usize = 16 * 1024;

/// A color literal in a document.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct ColorDecoration {
    /// The literal's text, never empty and at most [`MAX_COLOR_LITERAL`] bytes.
    pub range: Range<usize>,
    /// Red, green, blue and alpha channels as bytes.
    pub rgba: [u8; 4],
}

impl ColorDecoration {
    /// Checks the limits for a document of `length` bytes.
    ///
    /// # Errors
    /// Names the broken rule.
    pub const fn validate(&self, length: usize) -> Result<(), &'static str> {
        let range = &self.range;
        if range.start >= range.end || range.end > length {
            return Err("color range outside the document");
        }
        if range.end - range.start > MAX_COLOR_LITERAL {
            return Err("color literal too long");
        }
        Ok(())
    }
}

/// Checks a list of colors for a document of `length` bytes: at most [`MAX_COLORS`], each valid,
/// in increasing order and without overlaps.
///
/// # Errors
/// Names the first broken rule.
pub fn validate_colors(colors: &[ColorDecoration], length: usize) -> Result<(), &'static str> {
    if colors.len() > MAX_COLORS {
        return Err("too many colors");
    }
    let mut last_end = 0;
    for color in colors {
        color.validate(length)?;
        if color.range.start < last_end {
            return Err("colors overlap or are out of order");
        }
        last_end = color.range.end;
    }
    Ok(())
}

/// Parameters of [`super::method::FORMAT_COLOR`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct FormatColorParams {
    /// Id of the `[[language_tools]]` entry that reported the color.
    pub tool: String,
    /// The exact text of the literal as the tool reported it.
    pub literal: String,
    /// The color the user picked.
    pub rgba: [u8; 4],
}

/// Answer to [`super::method::FORMAT_COLOR`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct FormattedColor {
    /// The replacement for the literal: one line of at most [`MAX_COLOR_LITERAL`] bytes.
    pub text: String,
}

impl FormattedColor {
    /// Checks the limits.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.text.is_empty()
            || self.text.len() > MAX_COLOR_LITERAL
            || self.text.contains(['\r', '\n', '\0'])
        {
            Err("invalid formatted color")
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn color(range: Range<usize>) -> ColorDecoration {
        ColorDecoration {
            range,
            rgba: [170, 187, 204, 255],
        }
    }

    #[test]
    fn colors_round_trip_with_the_documented_field_names() -> Result<(), serde_json::Error> {
        let value = serde_json::to_value(color(3..7))?;
        assert_eq!(
            value,
            json!({"range": {"start": 3, "end": 7}, "rgba": [170, 187, 204, 255]})
        );
        assert_eq!(
            serde_json::from_value::<ColorDecoration>(value)?,
            color(3..7)
        );
        let params = FormatColorParams {
            tool: "colors".into(),
            literal: "#abc".into(),
            rgba: [1, 2, 3, 255],
        };
        assert_eq!(
            serde_json::to_value(&params)?,
            json!({"tool": "colors", "literal": "#abc", "rgba": [1, 2, 3, 255]})
        );
        Ok(())
    }

    #[test]
    fn color_lists_must_be_ordered_disjoint_and_bounded() {
        assert!(validate_colors(&[color(0..4), color(4..8)], 8).is_ok());
        assert!(validate_colors(&[color(4..8), color(0..4)], 8).is_err());
        assert!(validate_colors(&[color(0..5), color(4..8)], 8).is_err());
        assert!(validate_colors(&[color(2..2)], 8).is_err());
        assert!(validate_colors(&[color(4..9)], 8).is_err());
        assert!(validate_colors(&[color(0..MAX_COLOR_LITERAL + 1)], usize::MAX).is_err());
        let many: Vec<_> = (0..=MAX_COLORS).map(|at| color(at..at + 1)).collect();
        assert!(validate_colors(&many, usize::MAX).is_err());
        let limit = many.get(..MAX_COLORS).unwrap_or_default();
        assert!(validate_colors(limit, usize::MAX).is_ok());
    }

    #[test]
    fn formatted_colors_are_one_bounded_line() {
        let text = |text: &str| FormattedColor { text: text.into() };
        assert!(text("#aabbcc").validate().is_ok());
        assert!(text("").validate().is_err());
        assert!(text("#aa\nbb").validate().is_err());
        assert!(text(&"x".repeat(MAX_COLOR_LITERAL + 1)).validate().is_err());
    }
}
