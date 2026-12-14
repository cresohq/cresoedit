//! Find in a PDF: matching on one page's text layer, and the cursor over a query's results.
//!
//! Results arrive in chunks (pages searched so far); the cursor walks them in display order
//! (page edits reorder or hide hits).

use crate::model::{SearchHit, TextChar};

/// Folds a character for comparison: whitespace is one class, case optionally ignored.
fn fold(c: char, match_case: bool) -> char {
    if c.is_whitespace() {
        ' '
    } else if match_case {
        c
    } else {
        let mut lower = c.to_lowercase();
        match (lower.next(), lower.next()) {
            (Some(single), None) => single,
            _ => c,
        }
    }
}

/// Finds non-overlapping matches of `query` in one page's `chars`.
pub fn find(chars: &[TextChar], page: u32, query: &str, match_case: bool) -> Vec<SearchHit> {
    let needle: Vec<char> = query.chars().map(|c| fold(c, match_case)).collect();
    let hay: Vec<char> = chars
        .iter()
        .map(|entry| fold(entry.c, match_case))
        .collect();
    let mut hits = Vec::new();
    if needle.is_empty() || needle.len() > hay.len() {
        return hits;
    }
    let mut start = 0;
    while let Some(window) = hay.get(start..start + needle.len()) {
        if window == needle.as_slice() {
            hits.push(SearchHit {
                page,
                start: u32::try_from(start).unwrap_or(u32::MAX),
                len: u32::try_from(needle.len()).unwrap_or(u32::MAX),
            });
            start += needle.len();
        } else {
            start += 1;
        }
    }
    hits
}

/// One query's results and the current match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchCursor {
    query: String,
    match_case: bool,
    /// Every hit found so far, by source page.
    hits: Vec<SearchHit>,
    /// Indices for overlay refreshes without sorting all matches on each scroll.
    by_page: std::collections::HashMap<u32, Vec<usize>>,
    /// Page the next chunk starts at, or `None` when the document has been searched.
    next_page: Option<u32>,
    /// Index into `hits` of the current match.
    current: Option<usize>,
    /// Bumped for every new query so late chunks of an old one are ignored.
    generation: u64,
}

impl SearchCursor {
    /// Starts a new search; returns its generation. An empty query clears the results.
    pub fn start(&mut self, query: &str, match_case: bool) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        query.clone_into(&mut self.query);
        self.match_case = match_case;
        self.hits.clear();
        self.by_page.clear();
        self.current = None;
        self.next_page = (!query.is_empty()).then_some(0);
        self.generation
    }

    /// Every hit found so far, by source page.
    pub fn hits(&self) -> &[SearchHit] {
        &self.hits
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub const fn match_case(&self) -> bool {
        self.match_case
    }

    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The chunk to request next, if any.
    pub const fn pending_page(&self) -> Option<u32> {
        self.next_page
    }

    pub const fn is_searching(&self) -> bool {
        self.next_page.is_some()
    }

    /// Adds a chunk for `generation`; stale chunks are ignored. Selects the first visible hit
    /// when none is selected yet.
    pub fn add_chunk(
        &mut self,
        generation: u64,
        hits: Vec<SearchHit>,
        next_page: Option<u32>,
        display_order: &[u32],
    ) -> bool {
        if generation != self.generation || self.next_page.is_none() {
            return false;
        }
        for hit in hits {
            self.by_page
                .entry(hit.page)
                .or_default()
                .push(self.hits.len());
            self.hits.push(hit);
        }
        self.next_page = next_page;
        if self.current.is_none() {
            self.current = self.ordered(display_order).first().copied();
        }
        true
    }

    /// Stops requesting further chunks (after an error).
    pub const fn stop(&mut self) {
        self.next_page = None;
    }

    /// Hit indices in display order: by the page's display position, then text position.
    fn ordered(&self, display_order: &[u32]) -> Vec<usize> {
        let mut indices: Vec<(usize, u32, usize)> = self
            .hits
            .iter()
            .enumerate()
            .filter_map(|(index, hit)| {
                let position = display_order.iter().position(|page| *page == hit.page)?;
                Some((position, hit.start, index))
            })
            .collect();
        indices.sort_unstable();
        indices.into_iter().map(|(_, _, index)| index).collect()
    }

    /// Visible hits (on pages still in the document).
    pub fn visible_count(&self, display_order: &[u32]) -> usize {
        self.ordered(display_order).len()
    }

    /// The current match, if it is still visible, with its 1-based position.
    pub fn current(&self, display_order: &[u32]) -> Option<(usize, SearchHit)> {
        let current = self.current?;
        let position = self
            .ordered(display_order)
            .iter()
            .position(|index| *index == current)?;
        Some((position + 1, *self.hits.get(current)?))
    }

    /// Moves to the next (`forward`) or previous match, wrapping around.
    pub fn step(&mut self, forward: bool, display_order: &[u32]) -> Option<SearchHit> {
        let ordered = self.ordered(display_order);
        if ordered.is_empty() {
            return None;
        }
        let position = self
            .current
            .and_then(|current| ordered.iter().position(|index| *index == current));
        let next = match (position, forward) {
            (None, true) => 0,
            (None, false) => ordered.len() - 1,
            (Some(position), true) => (position + 1) % ordered.len(),
            (Some(position), false) => (position + ordered.len() - 1) % ordered.len(),
        };
        self.current = ordered.get(next).copied();
        self.current.and_then(|index| self.hits.get(index).copied())
    }

    /// Active match before filtering out deleted pages.
    pub fn active_hit(&self) -> Option<SearchHit> {
        self.hits.get(self.current?).copied()
    }

    /// Hits on one source page.
    pub fn hits_on(&self, source: u32) -> impl Iterator<Item = (bool, SearchHit)> + '_ {
        self.by_page
            .get(&source)
            .into_iter()
            .flatten()
            .filter_map(|&index| Some((self.current == Some(index), *self.hits.get(index)?)))
    }

    /// Status label such as `3 of 12`, `No results`, or `12+` while searching.
    pub fn label(&self, display_order: &[u32]) -> String {
        if self.query.is_empty() {
            return String::new();
        }
        let count = self.visible_count(display_order);
        let more = if self.is_searching() { "+" } else { "" };
        match (self.current(display_order), count) {
            (_, 0) if self.is_searching() => "Searching…".into(),
            (_, 0) => "No results".into(),
            (Some((position, _)), count) => format!("{position} of {count}{more}"),
            (None, count) => format!("{count}{more}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn hit(page: u32, start: u32) -> SearchHit {
        SearchHit {
            page,
            start,
            len: 3,
        }
    }

    #[test]
    fn chunks_accumulate_and_stale_generations_are_ignored() {
        let mut cursor = SearchCursor::default();
        let old = cursor.start("abc", false);
        let new = cursor.start("abd", true);
        assert_eq!(cursor.pending_page(), Some(0));
        assert!(!cursor.add_chunk(old, vec![hit(0, 0)], None, &[0, 1, 2]));
        assert!(cursor.add_chunk(new, vec![hit(1, 4), hit(1, 9)], Some(2), &[0, 1, 2]));
        assert_eq!(cursor.label(&[0, 1, 2]), "1 of 2+");
        assert!(cursor.add_chunk(new, vec![hit(2, 1)], None, &[0, 1, 2]));
        assert_eq!(cursor.label(&[0, 1, 2]), "1 of 3");
        assert!(!cursor.is_searching());
        assert!(!cursor.add_chunk(new, vec![hit(2, 2)], None, &[0, 1, 2]));
        cursor.start("", false);
        assert_eq!(cursor.pending_page(), None);
        assert_eq!(cursor.label(&[0]), "");
    }

    #[test]
    fn stepping_follows_display_order_and_wraps() {
        let mut cursor = SearchCursor::default();
        let generation = cursor.start("x", false);
        cursor.add_chunk(
            generation,
            vec![hit(0, 5), hit(2, 1), hit(1, 0)],
            None,
            &[2, 0, 1],
        );
        // Display order: page 2 first.
        assert_eq!(cursor.current(&[2, 0, 1]), Some((1, hit(2, 1))));
        assert_eq!(cursor.step(true, &[2, 0, 1]), Some(hit(0, 5)));
        assert_eq!(cursor.step(true, &[2, 0, 1]), Some(hit(1, 0)));
        assert_eq!(cursor.step(true, &[2, 0, 1]), Some(hit(2, 1)));
        assert_eq!(cursor.step(false, &[2, 0, 1]), Some(hit(1, 0)));
        // Deleting page 1 hides its hit.
        assert_eq!(cursor.visible_count(&[2, 0]), 2);
        assert_eq!(cursor.current(&[2, 0]), None);
        assert_eq!(cursor.step(true, &[2, 0]), Some(hit(2, 1)));
        assert_eq!(cursor.hits_on(2).filter(|(current, _)| *current).count(), 1);
        let empty = cursor.start("nothing", false);
        cursor.add_chunk(empty, Vec::new(), None, &[0]);
        assert_eq!(cursor.label(&[0]), "No results");
        assert_eq!(cursor.step(true, &[0]), None);
    }
}
