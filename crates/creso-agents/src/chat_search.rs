//! Full-text search over agent chats: matching words in titles, prompts, and replies, and the
//! snippet shown for a match.
//!
//! Matching ignores case (Unicode lowercase) and needs every word of the query in one text.
//! Tool calls, their output, and thinking blocks are not searched.

mod hits;
#[cfg(test)]
mod tests;

use std::ops::Range;

use crate::ChatMessageRole;

pub use hits::{ActiveChatSource, ChatSearchHit, search_active, search_archived};

/// Characters of a snippet before its first match.
const CONTEXT_BEFORE_CHARS: usize = 32;
/// Most characters of a snippet, ellipses not counted.
pub const SNIPPET_CHARS: usize = 140;
const ELLIPSIS: char = '…';

/// The words to look for, lowercased.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSearchQuery {
    terms: Vec<String>,
}

impl ChatSearchQuery {
    /// Splits `input` into lowercase words. Returns `None` when it holds no word.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let mut terms: Vec<String> = Vec::new();
        for word in input.split_whitespace() {
            let term: String = word.chars().flat_map(fold_char).collect();
            if !terms.contains(&term) {
                terms.push(term);
            }
        }
        (!terms.is_empty()).then_some(Self { terms })
    }

    /// The byte ranges in `text` of every occurrence of every word, sorted and merged, when
    /// `text` holds all words of the query; `None` otherwise.
    #[must_use]
    pub fn find(&self, text: &str) -> Option<Vec<Range<usize>>> {
        let mut ranges = if text.is_ascii() {
            self.find_ascii(text)?
        } else {
            self.find_unicode(text)?
        };
        ranges.sort_by_key(|range| (range.start, range.end));
        Some(merge(ranges))
    }

    fn find_ascii(&self, text: &str) -> Option<Vec<Range<usize>>> {
        let lowered = text.to_ascii_lowercase();
        let mut ranges = Vec::new();
        for term in &self.terms {
            let before = ranges.len();
            ranges.extend(
                lowered
                    .match_indices(term.as_str())
                    .map(|(start, found)| start..start + found.len()),
            );
            if ranges.len() == before {
                return None;
            }
        }
        Some(ranges)
    }

    fn find_unicode(&self, text: &str) -> Option<Vec<Range<usize>>> {
        let folded = Folded::new(text);
        let mut ranges = Vec::new();
        for term in &self.terms {
            let before = ranges.len();
            for (start, found) in folded.text.match_indices(term.as_str()) {
                if let Some(range) = folded.original_range(start..start + found.len(), text) {
                    ranges.push(range);
                }
            }
            if ranges.len() == before {
                return None;
            }
        }
        Some(ranges)
    }
}

/// Lowercased text and, for each of its bytes, where its character starts in the original.
struct Folded {
    text: String,
    origin: Vec<usize>,
}

impl Folded {
    fn new(text: &str) -> Self {
        let mut folded = String::with_capacity(text.len());
        let mut origin = Vec::with_capacity(text.len());
        for (start, ch) in text.char_indices() {
            for lower in fold_char(ch) {
                folded.push(lower);
                origin.resize(folded.len(), start);
            }
        }
        Self {
            text: folded,
            origin,
        }
    }

    /// Maps a range of the folded text to the whole original characters it came from.
    fn original_range(&self, folded: Range<usize>, text: &str) -> Option<Range<usize>> {
        let start = *self.origin.get(folded.start)?;
        let last = *self.origin.get(folded.end.checked_sub(1)?)?;
        let last_len = text.get(last..)?.chars().next()?.len_utf8();
        Some(start..last + last_len)
    }
}

/// Lowercases one character the same way for queries and texts. A final sigma (`ς`) counts as
/// `σ`, so a word matches whether it was written in upper or lower case.
fn fold_char(ch: char) -> impl Iterator<Item = char> {
    ch.to_lowercase()
        .map(|lower| if lower == 'ς' { 'σ' } else { lower })
}

fn merge(sorted: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(sorted.len());
    for range in sorted {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// A short excerpt of a text around its first match, on one line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snippet {
    /// The excerpt, whitespace collapsed, with `…` where it was cut.
    pub text: String,
    /// Byte ranges in `text` to mark as matches.
    pub marks: Vec<Range<usize>>,
}

/// Cuts a snippet of at most `max_chars` characters (plus ellipses) out of `text`, starting a
/// little before the first of `matches` (sorted byte ranges in `text`), and maps the matches
/// into it.
#[must_use]
pub fn snippet(text: &str, matches: &[Range<usize>], max_chars: usize) -> Snippet {
    let first = matches.first().map_or(0, |range| range.start);
    let start = text
        .get(..first)
        .and_then(|before| {
            before
                .char_indices()
                .rev()
                .nth(CONTEXT_BEFORE_CHARS.saturating_sub(1))
        })
        .map_or(0, |(index, _)| index);
    let mut out = String::new();
    if start > 0 {
        out.push(ELLIPSIS);
    }
    let mut marks: Vec<Range<usize>> = Vec::new();
    let mut pending = matches.iter().peekable();
    let mut taken = 0;
    let mut cut = false;
    for (index, ch) in text.get(start..).unwrap_or_default().char_indices() {
        let offset = start + index;
        if taken == max_chars {
            cut = true;
            break;
        }
        while pending.next_if(|range| range.end <= offset).is_some() {}
        let marked = pending.peek().is_some_and(|range| range.start <= offset);
        let ch = if ch.is_whitespace() { ' ' } else { ch };
        if ch == ' ' && (out.is_empty() || out.ends_with(' ') || out.ends_with(ELLIPSIS)) {
            continue;
        }
        let at = out.len();
        out.push(ch);
        taken += 1;
        if marked {
            match marks.last_mut() {
                Some(last) if last.end == at => last.end = out.len(),
                _ => marks.push(at..out.len()),
            }
        }
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    for mark in &mut marks {
        mark.end = mark.end.min(trimmed);
    }
    marks.retain(|mark| !mark.is_empty());
    if cut {
        out.push(ELLIPSIS);
    }
    Snippet { text: out, marks }
}

/// Where a chat matched the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMatch {
    /// Position in the chat's message list of the first matching prompt or reply; `None` when
    /// only the title matched.
    pub message_index: Option<usize>,
    /// Excerpt of that message (or of the title) with the words marked.
    pub snippet: Snippet,
    /// How many prompts and replies match.
    pub matching_messages: usize,
}

/// Searches a chat's `title` and its `messages` (role and text, in timeline order). System
/// notices are skipped. Returns `None` when neither the title nor any message matches.
#[must_use]
pub fn search_chat<'a>(
    query: &ChatSearchQuery,
    title: &str,
    messages: impl IntoIterator<Item = (ChatMessageRole, &'a str)>,
) -> Option<ChatMatch> {
    let mut first: Option<(usize, Snippet)> = None;
    let mut matching_messages = 0;
    for (index, (role, text)) in messages.into_iter().enumerate() {
        if role == ChatMessageRole::System {
            continue;
        }
        let Some(ranges) = query.find(text) else {
            continue;
        };
        matching_messages += 1;
        if first.is_none() {
            first = Some((index, snippet(text, &ranges, SNIPPET_CHARS)));
        }
    }
    if let Some((index, snippet)) = first {
        return Some(ChatMatch {
            message_index: Some(index),
            snippet,
            matching_messages,
        });
    }
    let ranges = query.find(title)?;
    Some(ChatMatch {
        message_index: None,
        snippet: snippet(title, &ranges, SNIPPET_CHARS),
        matching_messages: 0,
    })
}
