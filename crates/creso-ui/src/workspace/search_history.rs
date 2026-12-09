//! Browseable search field history: Project Search (query / include / exclude), Find in File
//! (find / replace), and Find in Terminal.
//!
//! Pure logic — no GPUI. Entry lists are persisted per project in
//! [`creso_projects::ProjectSearchSession`]; this module records entries and tracks the
//! Up/Down browse cursor and draft for each field.

use crate::workspace::input_history::FieldHistoryCursor;

/// Cap on remembered values per field (oldest dropped first).
pub(crate) const MAX_SEARCH_HISTORY: usize = 50;

/// Max stored length of a single history entry (UTF-8 bytes, clipped at a char boundary).
pub(crate) const MAX_SEARCH_HISTORY_ENTRY_BYTES: usize = 512;

/// Which project-search input the history cursor belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchHistoryField {
    Query,
    Include,
    Exclude,
}

/// Runtime Up/Down cursors for the three project-search fields.
#[derive(Debug, Clone, Default)]
pub(crate) struct ProjectSearchHistoryNav {
    pub(crate) query: FieldHistoryCursor,
    pub(crate) include: FieldHistoryCursor,
    pub(crate) exclude: FieldHistoryCursor,
}

impl ProjectSearchHistoryNav {
    pub(crate) const fn cursor_mut(
        &mut self,
        field: SearchHistoryField,
    ) -> &mut FieldHistoryCursor {
        match field {
            SearchHistoryField::Query => &mut self.query,
            SearchHistoryField::Include => &mut self.include,
            SearchHistoryField::Exclude => &mut self.exclude,
        }
    }
}

/// Records `value` at the end of `entries` (newest last), dropping empties and duplicates.
///
/// Returns `true` when the list changed.
pub(crate) fn remember_search_entry(entries: &mut Vec<String>, value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    let clipped = clip_history_entry(trimmed);
    if entries.last().is_some_and(|last| last == &clipped) {
        return false;
    }
    entries.retain(|existing| existing != &clipped);
    entries.push(clipped);
    if entries.len() > MAX_SEARCH_HISTORY {
        let drop_count = entries.len() - MAX_SEARCH_HISTORY;
        entries.drain(..drop_count);
    }
    true
}

/// Records a submitted `value` in `entries` and ends browsing in `cursor`.
///
/// Returns `true` when the list changed, so the caller only saves the session then.
pub(crate) fn record_history_entry(
    entries: &mut Vec<String>,
    cursor: &mut FieldHistoryCursor,
    value: &str,
) -> bool {
    cursor.abandon_browse();
    remember_search_entry(entries, value)
}

/// One Up (`older`) or Down step through `entries` for a field showing `current`.
///
/// Returns the value to show, or `None` when there is nothing further in that direction.
pub(crate) fn step_history(
    entries: &[String],
    cursor: &mut FieldHistoryCursor,
    current: &str,
    older: bool,
) -> Option<String> {
    if older {
        cursor.older(entries, current)
    } else {
        cursor.newer(entries)
    }
}

/// Clips a history value to [`MAX_SEARCH_HISTORY_ENTRY_BYTES`] on a char boundary.
pub(crate) fn clip_history_entry(value: &str) -> String {
    if value.len() <= MAX_SEARCH_HISTORY_ENTRY_BYTES {
        return value.to_owned();
    }
    let mut end = MAX_SEARCH_HISTORY_ENTRY_BYTES;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    value.get(..end).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_SEARCH_HISTORY, MAX_SEARCH_HISTORY_ENTRY_BYTES, clip_history_entry,
        record_history_entry, remember_search_entry, step_history,
    };
    use crate::workspace::input_history::FieldHistoryCursor;

    #[test]
    fn record_ends_browsing_and_reports_changes() {
        let mut entries = vec!["old".into(), "new".into()];
        let mut cursor = FieldHistoryCursor::default();
        assert_eq!(
            step_history(&entries, &mut cursor, "draft", true).as_deref(),
            Some("new")
        );
        assert!(!record_history_entry(&mut entries, &mut cursor, "new"));
        // Browsing ended: Down has no draft to return to.
        assert_eq!(step_history(&entries, &mut cursor, "new", false), None);
        assert!(record_history_entry(&mut entries, &mut cursor, "old"));
        assert_eq!(entries, vec!["new", "old"]);
    }

    #[test]
    fn step_browses_older_then_back_to_draft() {
        let entries = vec!["a".into(), "b".into()];
        let mut cursor = FieldHistoryCursor::default();
        let mut step = |older| step_history(&entries, &mut cursor, "typing", older);
        assert_eq!(step(true).as_deref(), Some("b"));
        assert_eq!(step(true).as_deref(), Some("a"));
        assert_eq!(step(true), None);
        assert_eq!(step(false).as_deref(), Some("b"));
        assert_eq!(step(false).as_deref(), Some("typing"));
        assert_eq!(step(false), None);
    }

    #[test]
    fn remember_skips_empty_and_duplicate_tail() {
        let mut entries = Vec::new();
        assert!(!remember_search_entry(&mut entries, "  "));
        assert!(remember_search_entry(&mut entries, " foo "));
        assert_eq!(entries, vec!["foo"]);
        assert!(!remember_search_entry(&mut entries, "foo"));
        assert!(remember_search_entry(&mut entries, "bar"));
        assert_eq!(entries, vec!["foo", "bar"]);
    }

    #[test]
    fn remember_moves_existing_entry_to_end() {
        let mut entries = vec!["a".into(), "b".into(), "c".into()];
        assert!(remember_search_entry(&mut entries, "a"));
        assert_eq!(entries, vec!["b", "c", "a"]);
    }

    #[test]
    fn remember_caps_list_length() {
        let mut entries = Vec::new();
        for i in 0..(MAX_SEARCH_HISTORY + 5) {
            assert!(remember_search_entry(&mut entries, &format!("q{i}")));
        }
        assert_eq!(entries.len(), MAX_SEARCH_HISTORY);
        assert_eq!(entries.first().map(String::as_str), Some("q5"));
        let newest = format!("q{}", MAX_SEARCH_HISTORY + 4);
        assert_eq!(entries.last().map(String::as_str), Some(newest.as_str()));
    }

    #[test]
    fn clip_history_entry_respects_byte_limit() {
        let oversized = "x".repeat(MAX_SEARCH_HISTORY_ENTRY_BYTES + 20);
        let clipped = clip_history_entry(&oversized);
        assert_eq!(clipped.len(), MAX_SEARCH_HISTORY_ENTRY_BYTES);
    }

    #[test]
    fn remember_clips_oversized_values() {
        let oversized = "y".repeat(MAX_SEARCH_HISTORY_ENTRY_BYTES + 8);
        let mut entries = Vec::new();
        assert!(remember_search_entry(&mut entries, &oversized));
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries.first().map(String::len),
            Some(MAX_SEARCH_HISTORY_ENTRY_BYTES)
        );
    }
}
