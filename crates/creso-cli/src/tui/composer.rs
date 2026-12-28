//! Multi-line composer text buffer, cursor movement, and command history.

use std::ops::Range;

/// Pure editing state for the TUI prompt input line.
#[derive(Debug, Default)]
pub(crate) struct Composer {
    pub(crate) text: String,
    pub(crate) cursor: usize,
    history: Vec<String>,
    history_index: Option<usize>,
    history_draft: String,
}

impl Composer {
    /// Returns `true` when the input buffer is empty.
    pub(crate) const fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Inserts a character at the cursor.
    pub(crate) fn insert_char(&mut self, ch: char) {
        self.end_browsing();
        self.text.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    /// Inserts a string (normalizing CRLF/CR to LF) at the cursor.
    pub(crate) fn insert_paste(&mut self, raw: &str) {
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        self.end_browsing();
        self.text.insert_str(self.cursor, &normalized);
        self.cursor += normalized.len();
    }

    /// Replaces the entire buffer and moves the cursor to the end.
    pub(crate) fn set_text(&mut self, value: String) {
        self.end_browsing();
        self.cursor = value.len();
        self.text = value;
    }

    /// Puts `text` in place of `range` and the cursor behind it.
    pub(crate) fn replace(&mut self, range: Range<usize>, text: &str) {
        if self.text.get(range.clone()).is_some() {
            self.end_browsing();
            self.cursor = range.start + text.len();
            self.text.replace_range(range, text);
        }
    }

    /// Whether the text is an earlier message that was brought back.
    pub(crate) const fn is_browsing(&self) -> bool {
        self.history_index.is_some()
    }

    /// An earlier message that is changed is a new one.
    fn end_browsing(&mut self) {
        self.history_index = None;
        self.history_draft.clear();
    }

    /// Clears the buffer and appends non-duplicate text to history.
    pub(crate) fn take_and_record(&mut self) {
        let raw = std::mem::take(&mut self.text);
        // A space in front decides that a text is a message, so it stays.
        let trimmed = raw.trim_end();
        self.cursor = 0;
        self.end_browsing();
        if !trimmed.is_empty() && self.history.last().map(String::as_str) != Some(trimmed) {
            self.history.push(trimmed.to_owned());
        }
    }

    /// Deletes the character before the cursor.
    pub(crate) fn backspace(&mut self) {
        if self.cursor > 0 {
            self.end_browsing();
            let prev = prev_char_boundary(&self.text, self.cursor);
            self.text.replace_range(prev..self.cursor, "");
            self.cursor = prev;
        }
    }

    /// Deletes the character at the cursor.
    pub(crate) fn delete(&mut self) {
        if self.cursor < self.text.len() {
            self.end_browsing();
            let next = next_char_boundary(&self.text, self.cursor);
            self.text.replace_range(self.cursor..next, "");
        }
    }

    /// Moves cursor left one character.
    pub(crate) fn move_left(&mut self) {
        self.cursor = prev_char_boundary(&self.text, self.cursor);
    }

    /// Moves cursor right one character.
    pub(crate) fn move_right(&mut self) {
        self.cursor = next_char_boundary(&self.text, self.cursor);
    }

    /// Moves the cursor one line up. Returns `false` in the first line.
    pub(crate) fn move_up(&mut self) -> bool {
        let (start, column) = self.line_and_column();
        let Some(end) = start.checked_sub(1) else {
            return false;
        };
        let before = self.text.get(..end).unwrap_or_default();
        let above = before.rfind('\n').map_or(0, |at| at + 1);
        self.cursor = self.at_column(above, column);
        true
    }

    /// Moves the cursor one line down. Returns `false` in the last line.
    pub(crate) fn move_down(&mut self) -> bool {
        let (_, column) = self.line_and_column();
        let rest = self.text.get(self.cursor..).unwrap_or_default();
        let Some(end) = rest.find('\n') else {
            return false;
        };
        self.cursor = self.at_column(self.cursor + end + 1, column);
        true
    }

    /// Start of the cursor's line and the characters between them.
    fn line_and_column(&self) -> (usize, usize) {
        let before = self.text.get(..self.cursor).unwrap_or_default();
        let start = before.rfind('\n').map_or(0, |at| at + 1);
        let column = before.get(start..).unwrap_or_default().chars().count();
        (start, column)
    }

    /// Position of `column` in the line that starts at `start`, or the end of a shorter line.
    fn at_column(&self, start: usize, column: usize) -> usize {
        let rest = self.text.get(start..).unwrap_or_default();
        let line = rest.split('\n').next().unwrap_or_default();
        let offset = line.char_indices().nth(column).map(|(at, _)| at);
        start + offset.unwrap_or(line.len())
    }

    /// Moves cursor to start of input.
    pub(crate) const fn move_home(&mut self) {
        self.cursor = 0;
    }

    /// Moves cursor to end of input.
    pub(crate) const fn move_end(&mut self) {
        self.cursor = self.text.len();
    }

    /// Deletes the word immediately before the cursor.
    pub(crate) fn delete_prev_word(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.end_browsing();
        let head = self.text.get(..self.cursor).unwrap_or("");
        let trimmed_len = head.trim_end().len();
        let word_start = head
            .get(..trimmed_len)
            .and_then(|s| s.rfind(char::is_whitespace).map(|idx| idx + 1))
            .unwrap_or(0);
        self.text.replace_range(word_start..self.cursor, "");
        self.cursor = word_start;
    }

    /// Recalls the previous history entry.
    pub(crate) fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next = match self.history_index {
            None => {
                self.history_draft.clone_from(&self.text);
                self.history.len().saturating_sub(1)
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_index = Some(next);
        if let Some(entry) = self.history.get(next) {
            self.text.clone_from(entry);
            self.cursor = self.text.len();
        }
    }

    /// Recalls the next history entry or restores the draft.
    pub(crate) fn history_next(&mut self) {
        let Some(idx) = self.history_index else {
            return;
        };
        if idx + 1 >= self.history.len() {
            self.history_index = None;
            self.text = std::mem::take(&mut self.history_draft);
            self.cursor = self.text.len();
        } else {
            let next = idx + 1;
            self.history_index = Some(next);
            if let Some(entry) = self.history.get(next) {
                self.text.clone_from(entry);
                self.cursor = self.text.len();
            }
        }
    }
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    s.get(..idx)
        .and_then(|head| head.char_indices().next_back().map(|(pos, _)| pos))
        .unwrap_or(0)
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    s.get(idx..)
        .and_then(|tail| tail.chars().next().map(|ch| idx + ch.len_utf8()))
        .unwrap_or(s.len())
}
