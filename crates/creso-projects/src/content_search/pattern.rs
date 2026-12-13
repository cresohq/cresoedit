//! Compiled search queries shared by Project Search, Replace All, and Find in File.
//!
//! A query is matched one line at a time (matches never span lines). Literal queries keep the
//! `memmem` / ASCII case-folding path; regular expressions are compiled once per search.

use std::ops::Range;

use memchr::memmem;
use regex::bytes::{Regex, RegexBuilder};

use super::replace::replace_literal;

/// Upper bound for a compiled regular expression, so a huge repetition fails fast with an error
/// instead of compiling for a long time.
const MAX_REGEX_SIZE: usize = 2 * 1024 * 1024;

/// How a query is matched.
///
/// With every option off, a search matches the literal query with ASCII-only case folding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SearchOptions {
    /// Match upper and lower case exactly.
    pub case_sensitive: bool,
    /// Treat the query as a regular expression (`regex` crate syntax).
    pub regex: bool,
    /// Only accept matches that neither start nor end inside a word.
    pub whole_word: bool,
}

impl SearchOptions {
    /// A literal search, as before regex and whole-word search existed.
    #[must_use]
    pub const fn literal(case_sensitive: bool) -> Self {
        Self {
            case_sensitive,
            regex: false,
            whole_word: false,
        }
    }
}

/// A query that cannot be compiled, with a one-line message for the search field.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SearchPatternError {
    message: String,
}

impl SearchPatternError {
    fn from_regex(err: &regex::Error) -> Self {
        let message = match err {
            regex::Error::CompiledTooBig(_) => String::from("Regex is too large"),
            other => {
                let text = other.to_string();
                // Syntax errors repeat the pattern with a caret; the last `error:` line says why.
                let reason = text
                    .lines()
                    .rev()
                    .find_map(|line| line.trim().strip_prefix("error:"))
                    .map_or_else(|| text.trim().to_owned(), |reason| reason.trim().to_owned());
                format!("Invalid regex: {reason}")
            }
        };
        Self { message }
    }
}

#[derive(Debug, Clone)]
enum Matcher {
    Literal {
        query: String,
        finder: Box<memmem::Finder<'static>>,
        case_sensitive: bool,
    },
    Regex(Regex),
}

/// A compiled query. Build it once per search and reuse it for every file and line.
#[derive(Debug, Clone)]
pub struct SearchPattern {
    matcher: Matcher,
    whole_word: bool,
}

impl SearchPattern {
    /// Compiles `query` (used as given, not trimmed) with `options`.
    ///
    /// # Errors
    ///
    /// Returns a [`SearchPatternError`] when `options.regex` is set and `query` is not a valid
    /// regular expression. Literal queries always compile.
    pub fn new(query: &str, options: SearchOptions) -> Result<Self, SearchPatternError> {
        let matcher = if options.regex {
            let regex = RegexBuilder::new(query)
                .case_insensitive(!options.case_sensitive)
                .size_limit(MAX_REGEX_SIZE)
                .build()
                .map_err(|err| SearchPatternError::from_regex(&err))?;
            Matcher::Regex(regex)
        } else {
            Matcher::Literal {
                query: query.to_owned(),
                finder: Box::new(memmem::Finder::new(query.as_bytes()).into_owned()),
                case_sensitive: options.case_sensitive,
            }
        };
        Ok(Self {
            matcher,
            whole_word: options.whole_word,
        })
    }

    /// Compiles a query as typed into a search field: a literal query is trimmed, as Project
    /// Search always did, while a regex is used exactly as typed (its spaces are part of it).
    ///
    /// # Errors
    ///
    /// See [`Self::new`].
    pub fn from_field(query: &str, options: SearchOptions) -> Result<Self, SearchPatternError> {
        let query = if options.regex { query } else { query.trim() };
        Self::new(query, options)
    }

    /// A literal query without whole-word matching. Never fails.
    #[must_use]
    pub fn literal(query: &str, case_sensitive: bool) -> Self {
        Self {
            matcher: Matcher::Literal {
                query: query.to_owned(),
                finder: Box::new(memmem::Finder::new(query.as_bytes()).into_owned()),
                case_sensitive,
            },
            whole_word: false,
        }
    }

    /// A query for a remote `grep`/`rg` that finds at least every line this pattern matches
    /// (case-insensitive, whole-word matching left to [`Self::find_in_line`]), and whether it
    /// is a regular expression.
    pub(crate) fn remote_prefilter(&self) -> (String, bool) {
        match &self.matcher {
            Matcher::Literal { query, .. } => (query.clone(), false),
            Matcher::Regex(regex) => (regex.as_str().to_owned(), true),
        }
    }

    /// Whether the query is empty: an empty pattern never matches.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match &self.matcher {
            Matcher::Literal { query, .. } => query.is_empty(),
            Matcher::Regex(regex) => regex.as_str().is_empty(),
        }
    }

    /// The first match in `line` (one line, without its line break) that starts at or after
    /// `start`. Empty matches are skipped, and so are matches that start or end inside a UTF-8
    /// character (possible with `(?-u)` regexes), so a replacement never splits a character.
    ///
    /// Whole word filters the regex's leftmost match at each position and then tries the next
    /// character, so another alternative at the same position (`a|ab` in `ab`) is not tried.
    #[must_use]
    pub fn find_in_line(&self, line: &[u8], start: usize) -> Option<Range<usize>> {
        if self.is_empty() {
            return None;
        }
        let mut pos = start;
        while pos <= line.len() {
            let found = self.raw_find(line, pos)?;
            if found.is_empty()
                || !is_char_boundary(line, found.start)
                || !is_char_boundary(line, found.end)
                || (self.whole_word && !is_whole_word(line, &found))
            {
                pos = next_char_start(line, found.start);
                continue;
            }
            return Some(found);
        }
        None
    }

    /// Every match in `line` (one line, without its line break), in order.
    pub fn find_iter_line<'a>(&'a self, line: &'a [u8]) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut pos = 0usize;
        std::iter::from_fn(move || {
            let found = self.find_in_line(line, pos)?;
            pos = found.end;
            Some(found)
        })
    }

    /// Byte ranges of every match in `text`, line by line (`\n` or `\r\n` line breaks).
    #[must_use]
    pub fn find_ranges(&self, text: &str) -> Vec<Range<usize>> {
        let mut ranges = Vec::new();
        if self.is_empty() {
            return ranges;
        }
        for (line_start, line) in lines_with_offsets(text.as_bytes()) {
            ranges.extend(
                self.find_iter_line(line)
                    .map(|range| line_start + range.start..line_start + range.end),
            );
        }
        ranges
    }

    /// The text that replaces the match at `range` in `line`.
    ///
    /// Regex patterns expand `$1`, `${name}`, and `$$` from the match's capture groups; literal
    /// patterns insert `replacement` unchanged.
    #[must_use]
    pub fn expand_replacement(
        &self,
        line: &[u8],
        range: Range<usize>,
        replacement: &str,
    ) -> String {
        let mut out = Vec::new();
        self.push_replacement(line, &range, replacement, &mut out);
        bytes_to_string(out)
    }

    /// Replaces every match in `text`. Returns the new text and the number of replacements.
    ///
    /// Without regex and whole-word matching this is a plain literal replacement of the query as
    /// compiled (not trimmed again).
    #[must_use]
    pub fn replace_all(&self, text: &str, replacement: &str) -> (String, usize) {
        if let Matcher::Literal {
            query,
            case_sensitive,
            ..
        } = &self.matcher
            && !self.whole_word
        {
            return replace_literal(text, query, replacement, *case_sensitive);
        }
        if self.is_empty() {
            return (text.to_owned(), 0);
        }

        let bytes = text.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut copied = 0usize;
        let mut count = 0usize;
        for (line_start, line) in lines_with_offsets(bytes) {
            for range in self.find_iter_line(line) {
                out.extend_from_slice(bytes.get(copied..line_start + range.start).unwrap_or(&[]));
                self.push_replacement(line, &range, replacement, &mut out);
                copied = line_start + range.end;
                count += 1;
            }
        }
        if count == 0 {
            return (text.to_owned(), 0);
        }
        out.extend_from_slice(bytes.get(copied..).unwrap_or(&[]));
        (bytes_to_string(out), count)
    }

    fn raw_find(&self, line: &[u8], start: usize) -> Option<Range<usize>> {
        match &self.matcher {
            Matcher::Literal {
                query,
                finder,
                case_sensitive,
            } => {
                let rest = line.get(start..)?;
                let found = if *case_sensitive {
                    finder.find(rest)?
                } else {
                    ascii_find_ignore_case(rest, query.as_bytes())?
                };
                Some(start + found..start + found + query.len())
            }
            Matcher::Regex(regex) => regex.find_at(line, start).map(|found| found.range()),
        }
    }

    fn push_replacement(
        &self,
        line: &[u8],
        range: &Range<usize>,
        replacement: &str,
        out: &mut Vec<u8>,
    ) {
        if let Matcher::Regex(regex) = &self.matcher
            && let Some(captures) = regex.captures_at(line, range.start)
            && captures.get(0).is_some_and(|whole| whole.range() == *range)
        {
            captures.expand(replacement.as_bytes(), out);
            return;
        }
        out.extend_from_slice(replacement.as_bytes());
    }
}

/// Finds `needle` in `haystack`, folding ASCII letters only.
pub(super) fn ascii_find_ignore_case(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let nlen = needle.len();
    if nlen == 0 {
        return Some(0);
    }
    if nlen > haystack.len() {
        return None;
    }

    let first_lo = needle.first()?.to_ascii_lowercase();
    let first_up = first_lo.to_ascii_uppercase();
    let mut start = 0usize;
    while start + nlen <= haystack.len() {
        let rest = haystack.get(start..)?;
        let rel = if first_lo == first_up {
            memchr::memchr(first_lo, rest)?
        } else {
            memchr::memchr2(first_lo, first_up, rest)?
        };
        let abs = start + rel;
        if haystack
            .get(abs..abs + nlen)
            .is_some_and(|window| window.eq_ignore_ascii_case(needle))
        {
            return Some(abs);
        }
        start = abs + 1;
    }
    None
}

/// Lines of `bytes` with their start offsets, without `\n` and a trailing `\r`.
fn lines_with_offsets(bytes: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let mut start = 0usize;
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let rest = bytes.get(start..).unwrap_or(&[]);
        let newline = memchr::memchr(b'\n', rest);
        done = newline.is_none();
        let (raw_end, next) = newline.map_or((bytes.len(), bytes.len()), |offset| {
            (start + offset, start + offset + 1)
        });
        let mut end = raw_end;
        if end > start && bytes.get(end - 1) == Some(&b'\r') {
            end -= 1;
        }
        let line = (start, bytes.get(start..end).unwrap_or(&[]));
        start = next;
        Some(line)
    })
}

fn bytes_to_string(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    }
}

/// Letters, digits (any script), and `_` make up words.
fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// A match is a whole word when it does not continue a word on either side.
fn is_whole_word(line: &[u8], range: &Range<usize>) -> bool {
    let continues = |inside: Option<char>, outside: Option<char>| {
        inside.is_some_and(is_word_char) && outside.is_some_and(is_word_char)
    };
    !continues(char_at(line, range.start), char_before(line, range.start))
        && !continues(char_before(line, range.end), char_at(line, range.end))
}

/// The character starting at byte `at`, if it is valid UTF-8.
fn char_at(bytes: &[u8], at: usize) -> Option<char> {
    let rest = bytes.get(at..)?;
    let chunk = rest.get(..rest.len().min(4))?;
    let valid = match std::str::from_utf8(chunk) {
        Ok(text) => text,
        Err(err) => std::str::from_utf8(chunk.get(..err.valid_up_to())?).ok()?,
    };
    valid.chars().next()
}

/// The character ending at byte `at`, if it is valid UTF-8.
fn char_before(bytes: &[u8], at: usize) -> Option<char> {
    (1..=at.min(4)).find_map(|len| {
        let chunk = bytes.get(at - len..at)?;
        std::str::from_utf8(chunk).ok()?.chars().next_back()
    })
}

/// Whether byte `at` starts a character (or is the end): not a UTF-8 continuation byte.
fn is_char_boundary(bytes: &[u8], at: usize) -> bool {
    !matches!(bytes.get(at), Some(0x80..=0xBF))
}

/// Start of the character after the one at `at` (one byte for invalid UTF-8 or past the end).
fn next_char_start(bytes: &[u8], at: usize) -> usize {
    let len = match bytes.get(at) {
        Some(0xC0..=0xDF) => 2,
        Some(0xE0..=0xEF) => 3,
        Some(0xF0..=0xF7) => 4,
        _ => 1,
    };
    at + len
}

#[cfg(test)]
mod tests;
