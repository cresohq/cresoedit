//! Shared draft and navigation state for text fields with history.

/// Up/Down browse state for one text field.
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

    /// Ends browsing if the field no longer displays the current history entry.
    pub(super) fn abandon_if_changed(&mut self, entries: &[String], current: &str) {
        if let Some(index) = self.cursor
            && entries.get(index).is_none_or(|entry| entry != current)
        {
            self.abandon_browse();
        }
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

#[cfg(test)]
mod tests {
    use super::FieldHistoryCursor;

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
    fn editing_a_recalled_entry_starts_a_new_draft() {
        let entries = vec!["old".into(), "new".into()];
        let mut cursor = FieldHistoryCursor::default();
        assert_eq!(cursor.older(&entries, "draft").as_deref(), Some("new"));
        cursor.abandon_if_changed(&entries, "new");
        assert_eq!(cursor.older(&entries, "new").as_deref(), Some("old"));
        cursor.abandon_if_changed(&entries, "edited");
        assert_eq!(cursor.newer(&entries), None);
        assert_eq!(cursor.older(&entries, "edited").as_deref(), Some("new"));
        assert_eq!(cursor.newer(&entries).as_deref(), Some("edited"));
    }
}
