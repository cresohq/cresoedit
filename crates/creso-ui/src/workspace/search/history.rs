//! Browseable project-search field history (query / include / exclude).
//!
//! Pure logic — no GPUI. Entry lists are persisted per project in
//! [`creso_projects::ProjectSearchSession`]; this module only tracks the Up/Down
//! browse cursor and draft for each field.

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

/// Up/Down browse state for one search field.
#[derive(Debug, Clone, Default)]
pub(crate) struct FieldHistoryCursor {
    /// Index into the field's entry list while browsing; `None` means the live draft.
    cursor: Option<usize>,
    /// Value restored when stepping Down past the newest entry.
    draft: String,
}

impl FieldHistoryCursor {
    /// Clears browse state after the user edits the field or leaves it.
    pub(crate) fn abandon_browse(&mut self) {
        self.cursor = None;
        self.draft.clear();
    }

    /// Steps toward older entries. Saves `current` as the draft on the first Up.
    ///
    /// Works with a filled or empty field. When `current` already equals the newest
    /// history entry, the first Up skips it and shows the previous one.
    ///
    /// Returns `None` when history is empty or there is nothing older to show.
    pub(crate) fn older(&mut self, entries: &[String], current: &str) -> Option<String> {
        if entries.is_empty() {
            self.abandon_browse();
            return None;
        }
        let next_idx = match self.cursor {
            None => {
                current.clone_into(&mut self.draft);
                let newest = entries.len() - 1;
                let current_trim = current.trim();
                if entries
                    .get(newest)
                    .is_some_and(|entry| entry.as_str() == current_trim)
                {
                    if newest == 0 {
                        return None;
                    }
                    newest - 1
                } else {
                    newest
                }
            }
            Some(0) => return None,
            Some(i) => i.min(entries.len() - 1).saturating_sub(1),
        };
        self.cursor = Some(next_idx);
        entries.get(next_idx).cloned()
    }

    /// Steps toward newer entries, then back to the draft.
    ///
    /// Returns `None` when already on the live draft.
    pub(crate) fn newer(&mut self, entries: &[String]) -> Option<String> {
        match self.cursor {
            None => None,
            Some(i) => {
                let idx = i.min(entries.len().saturating_sub(1));
                if idx + 1 < entries.len() {
                    let next = idx + 1;
                    self.cursor = Some(next);
                    entries.get(next).cloned()
                } else {
                    self.cursor = None;
                    Some(std::mem::take(&mut self.draft))
                }
            }
        }
    }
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
        FieldHistoryCursor, MAX_SEARCH_HISTORY, MAX_SEARCH_HISTORY_ENTRY_BYTES, clip_history_entry,
        remember_search_entry,
    };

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
    fn older_from_filled_field_skips_matching_newest() {
        let entries = vec!["old".into(), "mid".into(), "new".into()];
        let mut cursor = FieldHistoryCursor::default();

        // Field still shows the last search — first ↑ goes to the previous one.
        assert_eq!(cursor.older(&entries, "new").as_deref(), Some("mid"));
        assert_eq!(cursor.older(&entries, "ignored").as_deref(), Some("old"));
        assert!(cursor.older(&entries, "ignored").is_none());
    }

    #[test]
    fn older_from_empty_or_unrelated_shows_newest() {
        let entries = vec!["old".into(), "new".into()];
        let mut cursor = FieldHistoryCursor::default();
        assert_eq!(cursor.older(&entries, "").as_deref(), Some("new"));

        let mut cursor = FieldHistoryCursor::default();
        assert_eq!(cursor.older(&entries, "draft").as_deref(), Some("new"));
        assert_eq!(cursor.newer(&entries).as_deref(), Some("draft"));
    }

    #[test]
    fn older_and_newer_browse_then_restore_draft() {
        let entries = vec!["old".into(), "mid".into(), "new".into()];
        let mut cursor = FieldHistoryCursor::default();

        assert_eq!(cursor.older(&entries, "draft").as_deref(), Some("new"));
        assert_eq!(cursor.older(&entries, "ignored").as_deref(), Some("mid"));
        assert_eq!(cursor.older(&entries, "ignored").as_deref(), Some("old"));
        assert!(cursor.older(&entries, "ignored").is_none());

        assert_eq!(cursor.newer(&entries).as_deref(), Some("mid"));
        assert_eq!(cursor.newer(&entries).as_deref(), Some("new"));
        assert_eq!(cursor.newer(&entries).as_deref(), Some("draft"));
        assert!(cursor.newer(&entries).is_none());
    }

    #[test]
    fn older_on_empty_history_is_noop() {
        let mut cursor = FieldHistoryCursor::default();
        assert!(cursor.older(&[], "draft").is_none());
        assert!(cursor.newer(&[]).is_none());
    }

    #[test]
    fn abandon_browse_resets_cursor() {
        let entries = vec!["a".into(), "b".into()];
        let mut cursor = FieldHistoryCursor::default();
        assert!(cursor.older(&entries, "draft").is_some());
        cursor.abandon_browse();
        assert!(cursor.newer(&entries).is_none());
        assert_eq!(cursor.older(&entries, "fresh").as_deref(), Some("b"));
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
