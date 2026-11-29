//! Color-provider protocol. All offsets are UTF-8 bytes.

use std::borrow::Cow;
use std::ops::Range;

use serde::{Deserialize, Serialize};

/// API version for color providers.
pub const VERSION: u32 = 2;
/// Maximum text snapshot size for one color scan.
pub const MAX_SCAN_BYTES: usize = 512 * 1024;
/// Maximum number of color decorations returned per snapshot.
pub const MAX_MATCHES: usize = 8_192;

/// A color and its location in a document snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorMatch {
    /// Half-open UTF-8 byte range relative to the input snapshot.
    pub range: Range<usize>,
    /// Red, green, blue and alpha channels as bytes.
    pub rgba: [u8; 4],
}

/// One operation sent to a color provider over standard input.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ColorRequest<'a> {
    /// Find color literals and return their offsets and channels.
    Scan {
        /// Document snapshot, or a slice starting on a line boundary.
        text: Cow<'a, str>,
    },
    /// Format a new color in the style of the original literal.
    Format {
        /// Exact text of the original literal.
        literal: Cow<'a, str>,
        /// Replacement color channels.
        rgba: [u8; 4],
    },
}

/// One response emitted on standard output.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ColorResponse {
    /// Color ranges in increasing order.
    Matches {
        /// Recognized colors.
        colors: Vec<ColorMatch>,
    },
    /// Replacement for a literal, if recognized.
    Replacement {
        /// Text proposed by the provider.
        text: Option<String>,
    },
}
