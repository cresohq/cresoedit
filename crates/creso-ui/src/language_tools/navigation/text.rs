//! Pure text helpers for code navigation: lines and columns of byte offsets, line previews with
//! the match marked, labels for paths, and bounded reads of files that are not open.

use std::ops::Range;
use std::path::{Path, PathBuf};

/// Largest file read to show previews or to convert offsets.
pub(crate) const MAX_READ_BYTES: usize = 4 * 1024 * 1024;
/// Longest line text shown in a preview, in bytes.
const MAX_PREVIEW_BYTES: usize = 200;
/// Bytes kept before the match when a long line is cut.
const PREVIEW_LEAD_BYTES: usize = 60;
/// Marks a line cut at the start.
const ELLIPSIS: &str = "…";

/// `offset` clamped to `text` and moved back to a character boundary.
pub(crate) fn floor_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Start offsets of the lines of one text, for many lookups in the same file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub(crate) fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(
            text.bytes()
                .enumerate()
                .filter(|(_, byte)| *byte == b'\n')
                .map(|(index, _)| index + 1),
        );
        Self { starts }
    }

    /// Zero-based line of `offset`.
    pub(crate) fn line(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
    }

    /// Byte range of zero-based `line` without its line break (`\n` or `\r\n`).
    pub(crate) fn line_range(&self, text: &str, line: usize) -> Range<usize> {
        let start = self.starts.get(line).copied().unwrap_or(text.len());
        let end = self
            .starts
            .get(line + 1)
            .map_or(text.len(), |next| next.saturating_sub(1));
        let end = if text.get(..end).is_some_and(|before| before.ends_with('\r')) {
            end - 1
        } else {
            end
        };
        start.min(end)..end
    }
}

/// Where one byte offset is: zero-based line, zero-based column in characters, and the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) line: usize,
    pub(crate) column: usize,
    /// Byte range of the line without its line break.
    pub(crate) line_range: Range<usize>,
}

/// The place of `offset` in `text`, clamped to the text and to a character boundary.
pub(crate) fn place(text: &str, index: &LineIndex, offset: usize) -> Place {
    let offset = floor_boundary(text, offset);
    let line = index.line(offset);
    let line_range = index.line_range(text, line);
    let start = line_range.start.min(offset);
    let column = text
        .get(start..offset)
        .map_or(0, |part| part.chars().count());
    Place {
        line,
        column,
        line_range,
    }
}

/// One line of a file with the match marked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinePreview {
    /// The line, without leading whitespace and cut around the match when it is long.
    pub(crate) text: String,
    /// Byte range of the match in `text`; empty for a position.
    pub(crate) highlight: Range<usize>,
}

/// The line of `range.start` with the part of `range` on that line marked.
pub(crate) fn line_preview(text: &str, place: &Place, range: &Range<usize>) -> LinePreview {
    let line = text.get(place.line_range.clone()).unwrap_or_default();
    let base = place.line_range.start;
    let start = floor_boundary(line, range.start.saturating_sub(base));
    let end = floor_boundary(line, range.end.saturating_sub(base)).max(start);
    preview_of(line, start..end)
}

/// `line` trimmed and cut to the preview length, with `mark` (bytes in `line`) moved along.
pub(crate) fn preview_of(line: &str, mark: Range<usize>) -> LinePreview {
    let indent = line.len() - line.trim_start().len();
    let mut from = indent.min(mark.start);
    if mark.start.saturating_sub(from) > MAX_PREVIEW_BYTES - PREVIEW_LEAD_BYTES {
        from = floor_boundary(line, mark.start.saturating_sub(PREVIEW_LEAD_BYTES));
    }
    let to = floor_boundary(line, from + MAX_PREVIEW_BYTES).max(from);
    let shown = line.get(from..to).unwrap_or_default().trim_end();
    let prefix = if from > indent { ELLIPSIS } else { "" };
    let text = format!("{prefix}{shown}");
    let shift = |offset: usize| {
        (offset.saturating_sub(from).min(shown.len()) + prefix.len()).min(text.len())
    };
    LinePreview {
        highlight: shift(mark.start)..shift(mark.end.max(mark.start)),
        text,
    }
}

/// Characters of `range` on its first line, to select when a row opens.
pub(crate) fn selected_chars(text: &str, place: &Place, range: &Range<usize>) -> u32 {
    let start = floor_boundary(text, range.start);
    let end = floor_boundary(text, range.end.min(place.line_range.end)).max(start);
    text.get(start..end).map_or(0, |part| {
        u32::try_from(part.chars().count()).unwrap_or(u32::MAX)
    })
}

/// How a path is shown: relative to the project root inside it, the full path outside.
/// Returns the label and whether the file is outside the project.
pub(crate) fn path_label(path: &Path, root: Option<&Path>) -> (String, bool) {
    match root.and_then(|root| path.strip_prefix(root).ok()) {
        Some(relative) if !relative.as_os_str().is_empty() => {
            (relative.to_string_lossy().into_owned(), false)
        }
        _ => (path.to_string_lossy().into_owned(), true),
    }
}

/// A file read for navigation, or why it could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileText {
    Text(String),
    /// Missing or unreadable.
    Missing,
    /// Larger than [`MAX_READ_BYTES`].
    TooLarge,
    /// Not UTF-8 text.
    Binary,
}

impl FileText {
    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Missing | Self::TooLarge | Self::Binary => None,
        }
    }

    /// Wraps bytes read from disk.
    pub(crate) fn from_bytes(bytes: Vec<u8>, limit: usize) -> Self {
        if bytes.len() > limit {
            return Self::TooLarge;
        }
        String::from_utf8(bytes).map_or(Self::Binary, Self::Text)
    }
}

/// Reads `path` (local, or `ssh://` through the connection of its host), at most `limit`
/// bytes. Blocks.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(crate) fn read_file(path: &Path, limit: usize) -> FileText {
    use std::io::Read as _;
    if creso_ssh::is_remote(path) {
        return creso_ssh::ops::read(path).map_or(FileText::Missing, |bytes| {
            FileText::from_bytes(bytes, limit)
        });
    }
    let Ok(file) = std::fs::File::open(path) else {
        return FileText::Missing;
    };
    let mut bytes = Vec::new();
    let cap = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
    if file.take(cap).read_to_end(&mut bytes).is_err() {
        return FileText::Missing;
    }
    FileText::from_bytes(bytes, limit)
}

/// The path of a location as the editor stores it.
pub(crate) fn location_path(path: &str) -> PathBuf {
    PathBuf::from(path)
}
