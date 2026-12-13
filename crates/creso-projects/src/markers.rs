//! TODO Explorer: finds marker words such as `TODO`, `FIXME`, and `HACK` in the comments of
//! source files and in the text of Markdown and plain-text files.
//!
//! A marker counts only as a whole word (`TODOS` and `MY_TODO` do not) and matches
//! case-sensitively. In source code only comments count, so a `"TODO"` string in code is not a
//! marker.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::LanguageId;
use creso_core::comment_spans::CommentScanner;
use memchr::memmem;

mod query;
mod search;

pub use query::{MarkerQuery, filter_marker_hits};
pub use search::{MarkerSearchSummary, search_project_markers};

/// Longest message kept per marker, in characters.
const MAX_MESSAGE_CHARS: usize = 160;

/// The marker words to look for, in the order they were configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerSet {
    words: Vec<Arc<str>>,
}

impl MarkerSet {
    /// Builds a set from `words`, trimming them and dropping empty words and repeats.
    pub fn new<S: AsRef<str>>(words: &[S]) -> Self {
        let mut out: Vec<Arc<str>> = Vec::new();
        for word in words.iter().map(|word| word.as_ref().trim()) {
            if !word.is_empty() && !out.iter().any(|known| &**known == word) {
                out.push(Arc::from(word));
            }
        }
        Self { words: out }
    }

    /// The marker words.
    pub fn words(&self) -> &[Arc<str>] {
        &self.words
    }

    /// Whether there is nothing to look for.
    pub const fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The configured marker whose name equals `name`, ignoring case (`todo` → `TODO`).
    pub fn by_name(&self, name: &str) -> Option<&Arc<str>> {
        self.words
            .iter()
            .find(|word| word.eq_ignore_ascii_case(name))
    }

    /// Whether any marker word occurs anywhere in `bytes` (a cheap test before a file scan).
    fn occurs_in(&self, bytes: &[u8]) -> bool {
        self.words
            .iter()
            .any(|word| memmem::find(bytes, word.as_bytes()).is_some())
    }

    /// The leftmost whole-word marker in `text`: its byte offset and the marker. At the same
    /// offset the longer marker wins.
    fn find_in<'a>(&'a self, text: &[u8]) -> Option<(usize, &'a Arc<str>)> {
        let mut best: Option<(usize, &Arc<str>)> = None;
        for word in &self.words {
            let needle = word.as_bytes();
            let found = memmem::find_iter(text, needle).find(|&start| {
                let before = start.checked_sub(1).and_then(|at| text.get(at));
                let after = text.get(start + needle.len());
                !before.is_some_and(|&byte| is_word_byte(byte))
                    && !after.is_some_and(|&byte| is_word_byte(byte))
            });
            if let Some(start) = found {
                let better = best.is_none_or(|(at, known)| {
                    start < at || (start == at && word.len() > known.len())
                });
                if better {
                    best = Some((start, word));
                }
            }
        }
        best
    }
}

const fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// One marker found in a project file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerHit {
    /// Absolute path of the file.
    pub full_path: PathBuf,
    /// Forward-slash path relative to the project root.
    pub relative_path: String,
    /// One-based line number.
    pub line_number: usize,
    /// One-based character column of the marker.
    pub column: usize,
    /// The marker word as configured (`TODO`).
    pub marker: Arc<str>,
    /// The text after the marker, without an `(owner)` tag, a leading `:`, or a comment end.
    pub message: String,
}

/// A marker found in one line of text, before it gets a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMarker {
    /// One-based line number.
    pub line_number: usize,
    /// One-based character column of the marker.
    pub column: usize,
    /// The marker word as configured.
    pub marker: Arc<str>,
    /// The text after the marker (see [`MarkerHit::message`]).
    pub message: String,
}

/// Where markers count in a file.
#[derive(Debug, Clone)]
pub enum MarkerSyntax {
    /// Markdown and plain text: every line.
    Prose,
    /// Source code: only comments.
    Code(CommentScanner),
}

impl MarkerSyntax {
    /// The syntax for `path`, or `None` for files without an extension that are not a known
    /// build file (`LICENSE`, `.env`): they are skipped. Unknown extensions use common comment
    /// styles.
    pub fn for_path(path: &Path) -> Option<Self> {
        let language = LanguageId::from_path(path);
        if language == LanguageId::PlainText {
            let ext = path.extension().and_then(|ext| ext.to_str())?;
            return Some(
                if ext.eq_ignore_ascii_case("txt") || ext.eq_ignore_ascii_case("text") {
                    Self::Prose
                } else {
                    Self::Code(CommentScanner::generic())
                },
            );
        }
        Some(CommentScanner::for_language(language).map_or(Self::Prose, Self::Code))
    }
}

/// Finds the markers in `bytes` (UTF-8 text), at most one per line, calling `on_marker` for each
/// in line order. Returns early (with `false`) when `on_marker` returns `false`.
pub fn scan_text_markers(
    bytes: &[u8],
    mut syntax: MarkerSyntax,
    markers: &MarkerSet,
    mut on_marker: impl FnMut(LineMarker) -> bool,
) -> bool {
    if markers.is_empty() || !markers.occurs_in(bytes) {
        return true;
    }
    let mut ranges = Vec::new();
    for (index, raw) in bytes.split(|&byte| byte == b'\n').enumerate() {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        match &mut syntax {
            MarkerSyntax::Prose => {
                ranges.clear();
                ranges.push(0..line.len());
            }
            MarkerSyntax::Code(scanner) => scanner.comments_in_line(line, &mut ranges),
        }
        let found = ranges.iter().find_map(|range| {
            let segment = line.get(range.clone())?;
            let (offset, marker) = markers.find_in(segment)?;
            let rest = segment.get(offset + marker.len()..).unwrap_or(&[]);
            Some((range.start + offset, marker, rest))
        });
        if let Some((start, marker, rest)) = found {
            let hit = LineMarker {
                line_number: index + 1,
                column: char_count(line.get(..start).unwrap_or(&[])) + 1,
                marker: Arc::clone(marker),
                message: marker_message(rest),
            };
            if !on_marker(hit) {
                return false;
            }
        }
    }
    true
}

fn char_count(bytes: &[u8]) -> usize {
    String::from_utf8_lossy(bytes).chars().count()
}

/// The message after a marker: drops an `(owner)` tag, a leading `:` or `-`, a trailing
/// comment end (`*/`, `-->`), and surrounding whitespace.
fn marker_message(rest: &[u8]) -> String {
    let text = String::from_utf8_lossy(rest);
    let mut message = text.as_ref();
    if message.starts_with('(')
        && let Some(close) = message.find(')')
    {
        message = message.get(close + 1..).unwrap_or("");
    }
    message = message.trim_start();
    message = message
        .strip_prefix(':')
        .or_else(|| message.strip_prefix('-'))
        .unwrap_or(message)
        .trim();
    for end in ["*/", "-->"] {
        message = message.strip_suffix(end).unwrap_or(message).trim_end();
    }
    let mut out: String = message.chars().take(MAX_MESSAGE_CHARS).collect();
    if message.chars().count() > MAX_MESSAGE_CHARS {
        out.push('…');
    }
    out
}

/// Where the marker of `hit` is in `text` now, as a one-based line and column.
///
/// Edits may have moved it since the scan. Checks the recorded line first, then the nearest line with the same marker and
/// message. `None` when the marker is gone.
pub fn relocate_marker(text: &str, hit: &MarkerHit) -> Option<(usize, usize)> {
    let markers = MarkerSet {
        words: vec![Arc::clone(&hit.marker)],
    };
    let matches = |line: &str| {
        let (offset, marker) = markers.find_in(line.as_bytes())?;
        let rest = line.as_bytes().get(offset + marker.len()..).unwrap_or(&[]);
        (marker_message(rest) == hit.message)
            .then(|| char_count(line.as_bytes().get(..offset).unwrap_or(&[])) + 1)
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let recorded = hit.line_number.saturating_sub(1);
    let line_at = |index: usize| lines.get(index).map(|line| line.trim_end_matches('\r'));
    for distance in 0..lines.len() {
        let below = recorded.checked_add(distance);
        let above = recorded.checked_sub(distance).filter(|_| distance > 0);
        for index in [below, above].into_iter().flatten() {
            if let Some(column) = line_at(index).and_then(matches) {
                return Some((index + 1, column));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
