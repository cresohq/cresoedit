//! Filtering found markers by marker word and free text (`!todo login`).

use std::sync::Arc;

use super::{MarkerHit, MarkerSet};

/// A parsed TODO Explorer filter: the text after `!` in Quick Open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerQuery {
    /// Only this marker, when the first word names one (`todo` → `TODO`).
    pub marker: Option<Arc<str>>,
    /// Lowercase words that must all occur in the message or the relative path.
    pub words: Vec<String>,
}

impl MarkerQuery {
    /// Parses `raw` (`todo login`, `login`, or empty): a first word that names a marker in
    /// `markers` (ignoring case) filters by that marker; the other words narrow by text.
    pub fn parse(raw: &str, markers: &MarkerSet) -> Self {
        let mut words = raw.split_whitespace().peekable();
        let marker = words
            .peek()
            .and_then(|first| markers.by_name(first))
            .cloned();
        if marker.is_some() {
            words.next();
        }
        Self {
            marker,
            words: words.map(str::to_lowercase).collect(),
        }
    }

    /// Whether `hit` passes the filter.
    pub fn matches(&self, hit: &MarkerHit) -> bool {
        if self
            .marker
            .as_ref()
            .is_some_and(|marker| *marker != hit.marker)
        {
            return false;
        }
        if self.words.is_empty() {
            return true;
        }
        let message = hit.message.to_lowercase();
        let path = hit.relative_path.to_lowercase();
        self.words
            .iter()
            .all(|word| message.contains(word.as_str()) || path.contains(word.as_str()))
    }
}

/// The first `limit` markers in `hits` that pass `query`, in their order.
pub fn filter_marker_hits<'a>(
    hits: &'a [MarkerHit],
    query: &MarkerQuery,
    limit: usize,
) -> Vec<&'a MarkerHit> {
    hits.iter()
        .filter(|hit| query.matches(hit))
        .take(limit)
        .collect()
}
