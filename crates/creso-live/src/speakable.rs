//! Turns the agent's Markdown, as it arrives, into sentences that can be spoken.
//!
//! Code blocks and tables are left out, links and paths are shortened, and a sentence is handed
//! out as soon as it is complete, so speaking starts while the agent still writes.

mod clean;
#[cfg(test)]
mod tests;

use clean::clean;

/// A sentence without an end is cut here at the latest, in characters.
const LONGEST_SENTENCE: usize = 240;

/// A shorter sentence is spoken together with the next one: by itself the voice often garbles it.
const SHORTEST_SENTENCE: usize = 16;

/// Words whose final period does not end a sentence (lowercase, without that period).
const ABBREVIATIONS: &[&str] = &[
    "z.b", "d.h", "u.a", "o.ä", "bzw", "ca", "usw", "ggf", "vgl", "nr", "dr", "evtl", "inkl",
    "e.g", "i.e", "etc", "vs", "approx", "mr", "mrs",
];

/// One piece of the reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// A sentence to speak.
    Say(String),
    /// A code block, which only the transcript shows.
    Code,
    /// A table, which only the transcript shows.
    Table,
}

/// The pieces of a whole text.
pub(crate) fn pieces_of(text: &str) -> Vec<Piece> {
    let mut splitter = Speakable::default();
    let mut pieces = splitter.push(text);
    pieces.extend(splitter.finish());
    pieces
}

/// Whether somebody who only hears `text` knows every word of it: nothing is left out or
/// shortened. An underscore is spoken as a pause.
pub(crate) fn is_spoken_in_full(text: &str) -> bool {
    let words = |text: &str| {
        let words: Vec<String> = text.split_whitespace().map(ToOwned::to_owned).collect();
        words.join(" ")
    };
    let mut spoken = Vec::new();
    for piece in pieces_of(text) {
        let Piece::Say(sentence) = piece else {
            return false;
        };
        spoken.push(sentence);
    }
    words(&spoken.join(" ")) == words(&text.replace('_', " "))
}

/// Splits a growing reply into [`Piece`]s.
#[derive(Debug)]
pub struct Speakable {
    pending: String,
    line_start: bool,
    /// Fence characters of the open code block.
    fence: Option<&'static str>,
    in_table: bool,
    /// A short sentence that waits for the next one.
    short: Option<String>,
}

impl Default for Speakable {
    fn default() -> Self {
        Self {
            pending: String::new(),
            line_start: true,
            fence: None,
            in_table: false,
            short: None,
        }
    }
}

impl Speakable {
    /// Adds text and returns what is complete now.
    pub fn push(&mut self, delta: &str) -> Vec<Piece> {
        self.pending.push_str(delta);
        self.take(false)
    }

    /// Returns the rest, because the agent stopped writing or does something else first.
    pub fn finish(&mut self) -> Vec<Piece> {
        let mut pieces = self.take(true);
        pieces.extend(self.short.take().map(Piece::Say));
        *self = Self::default();
        pieces
    }

    /// Whether what comes next is normal text, not part of code or a table.
    pub(crate) fn is_in_text(&self) -> bool {
        let quotes = self.pending.bytes().filter(|byte| *byte == b'`').count();
        self.fence.is_none() && !self.in_table && quotes % 2 == 0
    }

    fn take(&mut self, finished: bool) -> Vec<Piece> {
        let mut pieces = Vec::new();
        while !self.pending.is_empty() {
            if self.line_start {
                match self.block_line(finished) {
                    BlockLine::Unknown => break,
                    BlockLine::Taken(piece) => {
                        if let Some(piece) = piece {
                            pieces.extend(self.short.take().map(Piece::Say));
                            pieces.push(piece);
                        }
                        continue;
                    }
                    BlockLine::Text => self.line_start = false,
                }
            }
            let Some((end, line_ended)) = sentence_end(&self.pending, finished) else {
                break;
            };
            let sentence: String = self.pending.drain(..end).collect();
            self.line_start = line_ended;
            if let Some(sentence) = clean(&sentence) {
                pieces.extend(self.join_short(sentence).map(Piece::Say));
            }
        }
        pieces
    }

    /// Puts a short sentence in front of the next one. Returns what can be spoken now.
    fn join_short(&mut self, sentence: String) -> Option<String> {
        let sentence = match self.short.take() {
            Some(short) => format!("{short} {sentence}"),
            None => sentence,
        };
        if sentence.chars().count() < SHORTEST_SENTENCE {
            self.short = Some(sentence);
            return None;
        }
        Some(sentence)
    }

    /// Takes a line that belongs to a code block or table.
    fn block_line(&mut self, finished: bool) -> BlockLine {
        let start = self.pending.trim_start_matches([' ', '\t']);
        let whole_line = finished || self.pending.contains('\n');
        if !whole_line && (start.is_empty() || matches!(start, "`" | "``" | "~" | "~~")) {
            return BlockLine::Unknown;
        }
        let opening = ["```", "~~~"]
            .into_iter()
            .find(|fence| start.starts_with(fence));
        let table_row = start.starts_with('|');
        if self.fence.is_none() && opening.is_none() && !table_row {
            self.in_table = false;
            return BlockLine::Text;
        }
        if !whole_line {
            return BlockLine::Unknown;
        }
        let piece = match (self.fence, opening) {
            (Some(open), Some(close)) if open == close => {
                self.fence = None;
                None
            }
            (Some(_), _) => None,
            (None, Some(open)) => {
                self.fence = Some(open);
                self.in_table = false;
                Some(Piece::Code)
            }
            (None, None) => (!std::mem::replace(&mut self.in_table, true)).then_some(Piece::Table),
        };
        let end = self
            .pending
            .find('\n')
            .map_or(self.pending.len(), |newline| newline + 1);
        self.pending.drain(..end);
        BlockLine::Taken(piece)
    }
}

enum BlockLine {
    /// Too little has arrived to tell.
    Unknown,
    /// Normal text.
    Text,
    /// The line was taken out.
    Taken(Option<Piece>),
}

/// Where the first sentence of `text` ends, and whether a line break ended it.
fn sentence_end(text: &str, finished: bool) -> Option<(usize, bool)> {
    let mut in_code = false;
    let mut last_gap = None;
    let mut count = 0_usize;
    for (index, ch) in text.char_indices() {
        let after = index + ch.len_utf8();
        count += 1;
        match ch {
            '\n' => return Some((after, true)),
            '`' => in_code = !in_code,
            ' ' if !in_code => last_gap = Some(after),
            '.' | '!' | '?' | '…' | ':' if !in_code => {
                let rest = text.get(after..).unwrap_or_default();
                let closing = rest.trim_start_matches(['"', '\'', '”', '“', '»', ')', '*', '_']);
                let next = closing.chars().next();
                let ends = next.map_or(finished, char::is_whitespace);
                if ends && !(ch == '.' && is_abbreviation(text.get(..index).unwrap_or_default())) {
                    return Some((after + rest.len() - closing.len(), false));
                }
            }
            _ => {}
        }
        if count >= LONGEST_SENTENCE
            && let Some(gap) = last_gap
        {
            return Some((gap, false));
        }
    }
    finished.then_some((text.len(), false))
}

/// Whether the period after `before` belongs to an abbreviation or a number such as "3. Mai".
fn is_abbreviation(before: &str) -> bool {
    let word = before
        .rsplit(|ch: char| ch.is_whitespace() || matches!(ch, '(' | '"' | '„' | '*'))
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let short_number =
        word.len() <= 2 && !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
    let single_letter = word.chars().count() == 1 && word.chars().all(char::is_alphabetic);
    short_number || single_letter || ABBREVIATIONS.contains(&word.as_str())
}
