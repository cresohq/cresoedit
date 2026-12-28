//! Regex and whole-word options of Find in File, and the matcher they compile to.
//!
//! With both options off the editor keeps its own literal search, exactly as before. With either
//! on, the query is compiled once into a [`SearchPattern`] (the same matcher Project Search uses)
//! and handed to the editor, which uses it for the match list, highlights, and the minimap.

use std::ops::Range;
use std::rc::Rc;

use creso_kit::base::input::{Rope, RopeExt as _, SearchQueryMatcher};
use creso_projects::{SearchOptions, SearchPattern};

/// The editor-side matcher: a compiled pattern, or no matches for an invalid one.
#[derive(Debug)]
pub(crate) struct PatternMatcher(Option<SearchPattern>);

impl SearchQueryMatcher for PatternMatcher {
    fn find_ranges(&self, text: &str) -> Vec<Range<usize>> {
        self.0
            .as_ref()
            .map_or_else(Vec::new, |pattern| pattern.find_ranges(text))
    }
}

#[derive(Debug)]
struct Compiled {
    query: String,
    options: SearchOptions,
    matcher: Rc<PatternMatcher>,
    error: Option<String>,
}

/// The two toggles of one find bar and the pattern compiled for its current query.
#[derive(Debug, Default)]
pub(crate) struct FindOptions {
    pub(crate) regex: bool,
    pub(crate) whole_word: bool,
    compiled: Option<Compiled>,
}

impl FindOptions {
    /// The matcher for `query`, or `None` while both toggles are off (the editor's own search).
    ///
    /// The same query and options return the same `Rc`, so the editor keeps the current match.
    pub(crate) fn matcher(
        &mut self,
        query: &str,
        case_sensitive: bool,
    ) -> Option<Rc<dyn SearchQueryMatcher>> {
        if !self.regex && !self.whole_word {
            self.compiled = None;
            return None;
        }
        let options = SearchOptions {
            case_sensitive,
            regex: self.regex,
            whole_word: self.whole_word,
        };
        let current = self
            .compiled
            .as_ref()
            .filter(|compiled| compiled.query == query && compiled.options == options);
        let matcher = if let Some(compiled) = current {
            Rc::clone(&compiled.matcher)
        } else {
            let (pattern, error) = match SearchPattern::new(query, options) {
                Ok(pattern) => (Some(pattern), None),
                Err(err) => (None, Some(err.to_string())),
            };
            let matcher = Rc::new(PatternMatcher(pattern));
            self.compiled = Some(Compiled {
                query: query.to_owned(),
                options,
                matcher: Rc::clone(&matcher),
                error,
            });
            matcher
        };
        Some(matcher)
    }

    /// Why the current query does not compile, shown at the field.
    pub(crate) fn error(&self) -> Option<&str> {
        self.compiled.as_ref()?.error.as_deref()
    }

    /// The compiled pattern while Regex is on, for expanding `$1` in replacements.
    pub(crate) fn regex_pattern(&self) -> Option<&SearchPattern> {
        if !self.regex {
            return None;
        }
        self.compiled.as_ref()?.matcher.0.as_ref()
    }
}

/// The replacement for the match at `range` (byte offsets into `text`), with `$1` / `${name}`
/// expanded from the match's capture groups.
pub(crate) fn expand_replacement(
    pattern: &SearchPattern,
    text: &Rope,
    range: Range<usize>,
    replacement: &str,
) -> String {
    let row = text.offset_to_point(range.start).row;
    let line_start = text.line_start_offset(row);
    let line = text.slice_line(row).to_string();
    let line = line.strip_suffix('\r').unwrap_or(&line);
    let in_line = range.start.saturating_sub(line_start)..range.end.saturating_sub(line_start);
    pattern.expand_replacement(line.as_bytes(), in_line, replacement)
}

#[cfg(test)]
mod tests;
