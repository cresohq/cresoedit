//! Multi-line composer text buffer, cursor movement, and command history.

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
        self.text.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    /// Inserts a string (normalizing CRLF/CR to LF) at the cursor.
    pub(crate) fn insert_paste(&mut self, raw: &str) {
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        self.text.insert_str(self.cursor, &normalized);
        self.cursor += normalized.len();
    }

    /// Replaces the entire buffer and moves the cursor to the end.
    pub(crate) fn set_text(&mut self, value: String) {
        self.cursor = value.len();
        self.text = value;
    }

    /// Takes the current buffer, clears it, and appends non-duplicate text to history.
    pub(crate) fn take_and_record(&mut self, override_text: Option<String>) -> String {
        let raw = override_text.unwrap_or_else(|| self.text.clone());
        let trimmed = raw.trim();
        self.text.clear();
        self.cursor = 0;
        self.history_index = None;
        self.history_draft.clear();
        if !trimmed.is_empty() && self.history.last().map(String::as_str) != Some(trimmed) {
            self.history.push(trimmed.to_owned());
        }
        raw
    }

    /// Deletes the character before the cursor.
    pub(crate) fn backspace(&mut self) {
        if self.cursor > 0 {
            let prev = prev_char_boundary(&self.text, self.cursor);
            self.text.replace_range(prev..self.cursor, "");
            self.cursor = prev;
        }
    }

    /// Deletes the character at the cursor.
    pub(crate) fn delete(&mut self) {
        if self.cursor < self.text.len() {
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
