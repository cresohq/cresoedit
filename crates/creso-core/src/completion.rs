//! Buffer-word completion: extract identifiers and rank prefix matches.
//!
//! Pure logic for a lightweight autocomplete that suggests words already present
//! in open buffers. No language-server dependency.

use std::collections::HashSet;

/// Maximum suggestions returned for one query.
pub const MAX_BUFFER_COMPLETIONS: usize = 50;
/// Minimum prefix length (Unicode scalar values) before auto-trigger shows a menu.
pub const MIN_AUTO_PREFIX_CHARS: usize = 2;
/// Minimum prefix length when the user explicitly invokes completions.
pub const MIN_INVOKED_PREFIX_CHARS: usize = 1;

/// Returns `true` when `ch` may appear inside an identifier-style word.
#[must_use]
pub fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Returns the identifier prefix ending at `offset` (UTF-8 bytes) in `text`.
///
/// `offset` is clamped to `text.len()`. If it falls inside a multi-byte character,
/// an empty prefix is returned.
#[must_use]
pub fn identifier_prefix(text: &str, offset: usize) -> &str {
    let offset = offset.min(text.len());
    if !text.is_char_boundary(offset) {
        return "";
    }
    let Some(before) = text.get(..offset) else {
        return "";
    };
    let mut start = before.len();
    for (idx, ch) in before.char_indices().rev() {
        if is_word_char(ch) {
            start = idx;
        } else {
            break;
        }
    }
    before.get(start..).unwrap_or("")
}

/// Yields every maximal run of [`is_word_char`] characters in `text`.
pub fn iter_words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        while let Some((idx, _)) = rest.char_indices().find(|(_, ch)| is_word_char(*ch)) {
            let after_skip = rest.get(idx..)?;
            let end = after_skip
                .char_indices()
                .find(|(_, ch)| !is_word_char(*ch))
                .map_or(after_skip.len(), |(i, _)| i);
            let word = after_skip.get(..end)?;
            rest = after_skip.get(end..).unwrap_or("");
            if word.len() >= 2 {
                return Some(word);
            }
        }
        None
    })
}

/// Collects unique buffer-word suggestions for `prefix` from `sources`.
///
/// Exact case-sensitive prefix matches are ranked before case-insensitive ones.
/// Within each group, shorter labels come first, then lexicographic order.
/// The current `prefix` itself is never suggested (nothing left to complete).
#[must_use]
pub fn suggest_buffer_words(sources: &[&str], prefix: &str, limit: usize) -> Vec<String> {
    if prefix.is_empty() || limit == 0 {
        return Vec::new();
    }

    let mut case_sensitive = Vec::new();
    let mut case_insensitive = Vec::new();
    let mut seen = HashSet::new();
    let prefix_lower = prefix.to_lowercase();

    for source in sources {
        for word in iter_words(source) {
            if word == prefix || !seen.insert(word) {
                continue;
            }
            if word.starts_with(prefix) {
                case_sensitive.push(word);
            } else if word_starts_with_ignore_case(word, prefix, &prefix_lower) {
                case_insensitive.push(word);
            }
        }
    }

    case_sensitive.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    case_insensitive.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));

    let mut out = Vec::with_capacity(limit.min(case_sensitive.len() + case_insensitive.len()));
    for word in case_sensitive.into_iter().chain(case_insensitive) {
        if out.len() >= limit {
            break;
        }
        out.push(word.to_owned());
    }
    out
}

fn word_starts_with_ignore_case(word: &str, prefix: &str, prefix_lower: &str) -> bool {
    let mut word_chars = word.chars();
    let mut matched = 0usize;
    for expected in prefix.chars() {
        let Some(actual) = word_chars.next() else {
            return false;
        };
        if !chars_eq_ignore_case(expected, actual) {
            return false;
        }
        matched += 1;
    }
    // Guard against empty / mismatched length bookkeeping; prefix_lower keeps
    // call sites honest when only ASCII is involved.
    matched == prefix_lower.chars().count()
}

fn chars_eq_ignore_case(left: char, right: char) -> bool {
    left == right
        || left.eq_ignore_ascii_case(&right)
        || left.to_lowercase().eq(right.to_lowercase())
}

/// Tracks Escape/click-out dismissal so autocomplete does not reopen at the same caret.
///
/// After the user dismisses the menu without moving the caret or editing, auto-triggered
/// completions stay suppressed until the caret leaves that byte offset (or an explicit
/// invoke clears the guard).
#[derive(Debug, Clone, Default)]
pub struct CompletionDismissState {
    suppressed_cursor: Option<usize>,
    last_open: bool,
    anchor_cursor: usize,
    anchor_text_len: usize,
}

/// Result of feeding the current completion-menu visibility into [`CompletionDismissState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionDismissAction {
    /// No extra UI work needed.
    None,
    /// Menu opened again at a caret the user already dismissed — close it.
    ForceClose,
}

impl CompletionDismissState {
    /// Updates dismissal tracking from the editor's current menu/caret/text fingerprint.
    pub fn note(&mut self, open: bool, cursor: usize, text_len: usize) -> CompletionDismissAction {
        if self.suppressed_cursor.is_some_and(|site| site != cursor) {
            self.suppressed_cursor = None;
        }

        if self.last_open
            && !open
            && cursor == self.anchor_cursor
            && text_len == self.anchor_text_len
        {
            self.suppressed_cursor = Some(cursor);
        }

        if open {
            self.anchor_cursor = cursor;
            self.anchor_text_len = text_len;
        }
        self.last_open = open;

        if open && self.suppressed_cursor == Some(cursor) {
            CompletionDismissAction::ForceClose
        } else {
            CompletionDismissAction::None
        }
    }

    /// Returns whether auto-triggered completions should stay hidden at `cursor`.
    #[must_use]
    pub fn suppresses_auto_at(&self, cursor: usize) -> bool {
        self.suppressed_cursor == Some(cursor)
    }

    /// Records an explicit user dismiss (Escape) at the current caret/text fingerprint.
    pub const fn mark_dismissed_at(&mut self, cursor: usize, text_len: usize) {
        self.suppressed_cursor = Some(cursor);
        self.anchor_cursor = cursor;
        self.anchor_text_len = text_len;
        self.last_open = false;
    }

    /// Clears suppression so the next auto/manual request may show again.
    pub const fn clear(&mut self) {
        self.suppressed_cursor = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CompletionDismissAction, CompletionDismissState, MAX_BUFFER_COMPLETIONS, identifier_prefix,
        iter_words, suggest_buffer_words,
    };

    #[test]
    fn identifier_prefix_reads_word_before_cursor() {
        assert_eq!(identifier_prefix("hello world", 5), "hello");
        assert_eq!(identifier_prefix("hello world", 6), "");
        assert_eq!(identifier_prefix("hello world", 8), "wo");
        assert_eq!(identifier_prefix("fn foo_bar(", 10), "foo_bar");
        assert_eq!(identifier_prefix("", 0), "");
        assert_eq!(identifier_prefix("abc", 99), "abc");
    }

    #[test]
    fn identifier_prefix_handles_unicode() {
        let text = "let αβγ = 1";
        let offset = text.find('=').unwrap_or(text.len());
        assert_eq!(identifier_prefix(text, offset - 1), "αβγ");
    }

    #[test]
    fn iter_words_skips_short_tokens() {
        let words: Vec<&str> = iter_words("a ab abc _x _xy").collect();
        assert_eq!(words, vec!["ab", "abc", "_x", "_xy"]);
    }

    #[test]
    fn suggest_ranks_case_sensitive_before_insensitive() {
        let text = "Apple apple Application apply";
        let hits = suggest_buffer_words(&[text], "App", MAX_BUFFER_COMPLETIONS);
        assert_eq!(
            hits,
            vec![
                String::from("Apple"),
                String::from("Application"),
                String::from("apple"),
                String::from("apply"),
            ]
        );
    }

    #[test]
    fn suggest_excludes_exact_prefix_and_respects_limit() {
        let text = "foo foobar foobaz food";
        let hits = suggest_buffer_words(&[text], "foo", 2);
        assert_eq!(hits, vec![String::from("food"), String::from("foobar")]);
    }

    #[test]
    fn suggest_merges_multiple_sources_deduped() {
        let hits = suggest_buffer_words(&["alpha alpine", "alpha altar"], "al", 10);
        assert_eq!(
            hits,
            vec![
                String::from("alpha"),
                String::from("altar"),
                String::from("alpine"),
            ]
        );
    }

    #[test]
    fn dismiss_suppresses_until_caret_moves() {
        let mut state = CompletionDismissState::default();
        assert_eq!(state.note(true, 4, 10), CompletionDismissAction::None);
        assert_eq!(state.note(false, 4, 10), CompletionDismissAction::None);
        assert!(state.suppresses_auto_at(4));
        assert_eq!(state.note(true, 4, 10), CompletionDismissAction::ForceClose);
        assert_eq!(state.note(false, 4, 10), CompletionDismissAction::None);
        assert!(state.suppresses_auto_at(4));

        assert_eq!(state.note(false, 5, 10), CompletionDismissAction::None);
        assert!(!state.suppresses_auto_at(4));
        assert!(!state.suppresses_auto_at(5));
    }

    #[test]
    fn accept_edit_does_not_suppress() {
        let mut state = CompletionDismissState::default();
        assert_eq!(state.note(true, 4, 10), CompletionDismissAction::None);
        // Enter accepts: caret and text both change as the menu closes.
        assert_eq!(state.note(false, 8, 14), CompletionDismissAction::None);
        assert!(!state.suppresses_auto_at(4));
        assert!(!state.suppresses_auto_at(8));
    }

    #[test]
    fn clear_allows_auto_again_at_same_caret() {
        let mut state = CompletionDismissState::default();
        state.note(true, 3, 6);
        state.note(false, 3, 6);
        assert!(state.suppresses_auto_at(3));
        state.clear();
        assert!(!state.suppresses_auto_at(3));
        assert_eq!(state.note(true, 3, 6), CompletionDismissAction::None);
    }

    #[test]
    fn mark_dismissed_blocks_immediate_reopen() {
        let mut state = CompletionDismissState::default();
        state.note(true, 2, 5);
        state.mark_dismissed_at(2, 5);
        assert!(state.suppresses_auto_at(2));
        assert_eq!(state.note(true, 2, 5), CompletionDismissAction::ForceClose);
    }
}
