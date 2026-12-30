//! Turns the agent's Markdown, as it arrives, into sentences that can be spoken.
//!
//! Code blocks and tables are left out, links and paths are shortened, and a sentence is handed
//! out as soon as it is complete, so speaking starts while the agent still writes.

mod clean;
#[cfg(test)]
mod tests;

use crate::script::{is_syllable, spoken_length, weight};
use clean::clean;

/// A sentence without an end is cut here at the latest, as a [`spoken_length`].
const LONGEST_SENTENCE: usize = 240;

/// A sentence with a shorter [`spoken_length`] is spoken together with the next one: by itself the
/// voice often garbles it.
const SHORTEST_SENTENCE: usize = 16;

/// Words whose final period does not end a sentence (lowercase, without that period).
const ABBREVIATIONS: &[&str] = &[
    "z.b", "d.h", "u.a", "o.ä", "bzw", "ca", "usw", "ggf", "vgl", "nr", "dr", "evtl", "inkl",
    "e.g", "i.e", "etc", "vs", "approx", "mr", "mrs", "cf", "p.ex", "p.ej", "ex", "ej", "sra",
    "núm", "pág", "ecc", "т.е", "т.д", "т.п", "т.к", "напр", "см",
];

/// What may close a sentence after its mark.
const CLOSING: &[char] = &[
    '"', '\'', '”', '“', '»', ')', '*', '_', '’', '」', '』', '）', '】', '》',
];

/// One piece of the reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    /// A sentence to speak.
    Say(String),
    /// A code block, which only the transcript shows.
    Code,
    /// A table, which only the transcript shows.
    Table,
}

/// The pieces of a whole text, in which web addresses are called `link`.
pub(crate) fn pieces_of(text: &str, link: &'static str) -> Vec<Piece> {
    let mut splitter = Speakable::new(link);
    let mut pieces = splitter.push(text);
    pieces.extend(splitter.finish());
    pieces
}

/// Whether somebody who only hears `text` knows every word of it: nothing is left out or
/// shortened. An underscore is spoken as a pause.
pub(crate) fn is_spoken_in_full(text: &str) -> bool {
    // Without the spaces, because not every sentence ends with one.
    let written = |text: &str| text.split_whitespace().collect::<String>();
    let mut spoken = String::new();
    for piece in pieces_of(text, "Link") {
        let Piece::Say(sentence) = piece else {
            return false;
        };
        spoken.push_str(&sentence);
    }
    written(&spoken) == written(&text.replace('_', " "))
}

/// Splits a growing reply into [`Piece`]s.
#[derive(Debug)]
pub(crate) struct Speakable {
    /// Said instead of a web address.
    link: &'static str,
    pending: String,
    line_start: bool,
    /// Fence characters of the open code block.
    fence: Option<&'static str>,
    in_table: bool,
    /// A short sentence that waits for the next one.
    short: Option<String>,
}

impl Speakable {
    pub(crate) const fn new(link: &'static str) -> Self {
        Self {
            link,
            pending: String::new(),
            line_start: true,
            fence: None,
            in_table: false,
            short: None,
        }
    }

    /// Forgets the text so far.
    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.link);
    }

    /// Adds text and returns what is complete now.
    pub(crate) fn push(&mut self, delta: &str) -> Vec<Piece> {
        self.pending.push_str(delta);
        self.take(false)
    }

    /// Returns the rest, because the agent stopped writing or does something else first.
    pub(crate) fn finish(&mut self) -> Vec<Piece> {
        let mut pieces = self.take(true);
        pieces.extend(self.short.take().map(Piece::Say));
        self.clear();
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
            if let Some(sentence) = clean(&sentence, self.link) {
                pieces.extend(self.join_short(sentence).map(Piece::Say));
            }
        }
        pieces
    }

    /// Puts a short sentence in front of the next one. Returns what can be spoken now.
    fn join_short(&mut self, sentence: String) -> Option<String> {
        let sentence = match self.short.take() {
            Some(short) if ends_wide(&short) => format!("{short}{sentence}"),
            Some(short) => format!("{short} {sentence}"),
            None => sentence,
        };
        // Never put the next sentence at risk if the voice gets stuck on a number.
        if spoken_length(&sentence) < SHORTEST_SENTENCE && !has_number(&sentence) {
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

pub(crate) fn has_number(text: &str) -> bool {
    text.bytes().any(|byte| byte.is_ascii_digit())
}

/// Whether `text` ends with a mark that needs no space after it.
pub(crate) fn ends_wide(text: &str) -> bool {
    text.trim_end_matches(CLOSING)
        .ends_with(['。', '！', '？', '，', '、', '；', '：'])
}

/// Where the first sentence of `text` ends, and whether a line break ended it.
fn sentence_end(text: &str, finished: bool) -> Option<(usize, bool)> {
    let mut in_code = false;
    let mut last_gap = None;
    let mut last_comma = None;
    let mut before = None;
    let mut count = 0_usize;
    for (index, ch) in text.char_indices() {
        let after = index + ch.len_utf8();
        count += weight(ch);
        match ch {
            '\n' => return Some((after, true)),
            '`' => in_code = !in_code,
            ' ' if !in_code => last_gap = Some(after),
            '，' | '、' | '；' | '：' if !in_code => last_comma = Some(after),
            ',' if !in_code && before.is_some_and(is_syllable) => last_comma = Some(after),
            // No space follows these, but maybe more marks or quotes that are not there yet.
            '。' | '！' | '？' if !in_code => {
                let rest = text.get(after..).unwrap_or_default();
                // In Chinese, "“" opens a quote.
                let next = rest.trim_start_matches(|ch| {
                    "。！？!?…".contains(ch) || (ch != '“' && CLOSING.contains(&ch))
                });
                if finished || !next.is_empty() {
                    return Some((after + rest.len() - next.len(), false));
                }
            }
            '.' | '!' | '?' | '…' | ':' if !in_code => {
                let rest = text.get(after..).unwrap_or_default();
                let closing = rest.trim_start_matches(CLOSING);
                let next = closing.chars().next();
                let ends = next.map_or(finished, |next| {
                    next.is_whitespace() || (matches!(ch, '!' | '?') && is_syllable(next))
                });
                if ends
                    && !(ch == '.'
                        && is_abbreviation(
                            text.get(..index).unwrap_or_default(),
                            closing.trim_start(),
                        ))
                {
                    return Some((after + rest.len() - closing.len(), false));
                }
            }
            _ => {}
        }
        before = Some(ch);
        if count >= LONGEST_SENTENCE
            // Between words that are written without spaces, a comma is the better place.
            && let Some(gap) = last_comma.or(last_gap)
        {
            return Some((gap, false));
        }
    }
    finished.then_some((text.len(), false))
}

/// Whether the period after `before` belongs to an abbreviation or a number such as "3. Mai".
fn is_abbreviation(before: &str, following: &str) -> bool {
    let word = before
        .rsplit(|ch: char| ch.is_whitespace() || matches!(ch, '(' | '"' | '„' | '*'))
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let short_number =
        word.len() <= 2 && !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
    let single_letter = word.chars().count() == 1
        && word
            .chars()
            .all(|ch| ch.is_alphabetic() && !is_syllable(ch));
    if short_number {
        // Wait for a possible month name in streamed text, but keep the next
        // sentence separate when the preceding one ends in a number.
        return before.trim() == word
            || following.starts_with(char::is_lowercase)
            || clean::starts_with_month(following);
    }
    single_letter || ABBREVIATIONS.contains(&word.as_str())
}
