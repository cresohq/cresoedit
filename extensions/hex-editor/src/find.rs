//! The Find and Go to Offset prompts.

use std::sync::atomic::AtomicBool;

use creso_core::hex::{MAX_NEEDLE, SearchQuery, find, parse_hex_bytes, parse_offset};

use crate::doc::{HexDoc, tool};

/// The bytes a find query stands for, or why it cannot be searched. `None` for an empty one.
pub(crate) fn query_bytes(text: &str, text_mode: bool) -> Result<Option<Vec<u8>>, &'static str> {
    if text.is_empty() {
        return Ok(None);
    }
    let bytes = if text_mode {
        text.as_bytes().to_vec()
    } else {
        parse_hex_bytes(text).ok_or("Type whole bytes, for example DE AD BE EF")?
    };
    if bytes.len() > MAX_NEEDLE {
        return Err("The query is too long");
    }
    Ok(Some(bytes))
}

impl HexDoc {
    /// Enter in a prompt; returns the text next to the field.
    pub(crate) fn submit(&mut self, id: &str, text: &str, backwards: bool) -> String {
        match id {
            tool::FIND => self.find_next(text, backwards),
            tool::GOTO => self.go_to(text),
            _ => String::new(),
        }
    }

    fn go_to(&mut self, text: &str) -> String {
        let Some(offset) = parse_offset(text) else {
            return "Type a decimal offset or a hex one such as 0x1F".into();
        };
        if offset > self.len() {
            return format!("The file has 0x{:X} bytes", self.len());
        }
        self.cursor.move_to(offset, false);
        String::new()
    }

    /// Finds the next (or previous) match from the cursor, wrapping around the end.
    fn find_next(&mut self, text: &str, backwards: bool) -> String {
        let needle = match query_bytes(text, self.search.text_mode) {
            Ok(Some(needle)) => needle,
            Ok(None) => {
                self.found = None;
                return String::new();
            }
            Err(message) => return message.into(),
        };
        let query = SearchQuery {
            needle,
            ignore_ascii_case: self.search.text_mode && !self.search.match_case,
        };
        // Enter again moves past the match under the cursor.
        let on_match = self
            .current_match()
            .is_some_and(|range| range.start == self.cursor.offset);
        let found = find(
            &self.buffer.snapshot(),
            &query,
            self.cursor.offset,
            !backwards,
            !on_match,
            &AtomicBool::new(false),
        );
        match found {
            Ok(Some(start)) => {
                let end = start + query.needle.len() as u64;
                self.found = Some((start..end, self.buffer.revision()));
                self.cursor.move_to(start, false);
                format!("At 0x{start:X}")
            }
            Ok(None) => {
                self.found = None;
                "No results".into()
            }
            Err(error) => format!("Search failed: {error}"),
        }
    }
}
