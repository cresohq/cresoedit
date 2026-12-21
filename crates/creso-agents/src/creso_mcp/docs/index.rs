//! Sections of the embedded documentation and the word index `search_docs` ranks them with.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::DocTopic;
use super::sources::{self, GIT_REF, SOURCES};

/// Common words a query may contain that say nothing about the topic.
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "be", "can", "change", "do", "does", "for", "get", "how", "i", "in",
    "is", "it", "me", "my", "of", "off", "on", "or", "the", "to", "turn", "what", "when", "where",
    "which", "with", "you",
];

/// Score of a query word found in a section's heading.
const HEADING_WEIGHT: u32 = 6;
/// Score of a query word found in the title of the section's file.
const TITLE_WEIGHT: u32 = 2;
/// Most times one word counts in a section's text, so long sections do not win by length.
const MAX_BODY_HITS: u32 = 5;
/// Extra score when the whole query appears as written in the heading or text.
const PHRASE_BONUS: u32 = 10;

/// One heading of a documentation file and the text under it.
#[derive(Debug)]
pub(super) struct Section {
    /// Topic id of the file.
    pub(super) topic: &'static str,
    /// Heading text without the leading `#`s (the file's title for its introduction).
    pub(super) heading: String,
    /// Markdown from the heading to the next heading of the same or a higher level.
    markdown: &'static str,
    /// Text from below the heading to the next heading of any level.
    own_text: &'static str,
    heading_words: Vec<String>,
    title_words: Vec<String>,
    body_words: HashMap<String, u32>,
    heading_lower: String,
    own_lower: String,
}

impl Section {
    /// Markdown of the section, including its subsections.
    pub(super) const fn markdown(&self) -> &'static str {
        self.markdown
    }

    /// The first line of the section's own text that contains a word of `query`, without list
    /// or table markers and cut to `max_chars`.
    pub(super) fn excerpt(&self, query: &str, max_chars: usize) -> String {
        let needles: Vec<String> = query_words(query);
        let lines = || {
            self.own_text
                .lines()
                .map(clean_line)
                .filter(|line| !line.is_empty() && !line.starts_with("```"))
        };
        let matches = |line: &str| {
            let lower = line.to_lowercase();
            needles
                .iter()
                .filter(|needle| lower.contains(needle.as_str()))
                .count()
        };
        // The first line with the most query words, else the first line.
        let mut best: Option<(usize, &str)> = None;
        for line in lines() {
            let found = matches(line);
            if found > 0 && best.is_none_or(|(most, _)| found > most) {
                best = Some((found, line));
            }
        }
        let line = best
            .map(|(_, line)| line)
            .or_else(|| lines().next())
            .unwrap_or(self.heading.as_str());
        cut_chars(line, max_chars)
    }

    fn score(&self, words: &[String], phrase: &str) -> u32 {
        let mut matched = 0_u32;
        let mut total = 0_u32;
        for word in words {
            let in_heading = count(&self.heading_words, word);
            let in_body = self
                .body_words
                .get(word)
                .copied()
                .unwrap_or(0)
                .min(MAX_BODY_HITS);
            if in_heading + in_body > 0 {
                matched += 1;
            }
            let in_title = u32::from(self.title_words.iter().any(|title| title == word));
            total += in_heading * HEADING_WEIGHT + in_body + in_title * TITLE_WEIGHT;
        }
        if matched == 0 {
            return 0;
        }
        total *= matched;
        if phrase.chars().count() > 3
            && (self.heading_lower.contains(phrase) || self.own_lower.contains(phrase))
        {
            total += PHRASE_BONUS;
        }
        total
    }
}

/// Every section of every topic, built once on first use.
#[derive(Debug)]
pub(super) struct DocIndex {
    topics: Vec<DocTopic>,
    sections: Vec<Section>,
}

impl DocIndex {
    /// The index of the embedded topics, built on the first call.
    pub(super) fn get() -> &'static Self {
        static TEXTS: OnceLock<Vec<String>> = OnceLock::new();
        static INDEX: OnceLock<DocIndex> = OnceLock::new();
        INDEX.get_or_init(|| {
            let texts =
                TEXTS.get_or_init(|| SOURCES.iter().map(|doc| doc.prepare(GIT_REF)).collect());
            Self::build(&sources::prepared(SOURCES, texts))
        })
    }

    /// Splits `topics` into sections.
    pub(super) fn build(topics: &[DocTopic]) -> Self {
        Self {
            topics: topics.to_vec(),
            sections: topics.iter().flat_map(split_sections).collect(),
        }
    }

    /// The topic with this id, ignoring case.
    pub(super) fn topic(&self, id: &str) -> Option<&DocTopic> {
        let id = id.trim();
        self.topics
            .iter()
            .find(|topic| topic.id.eq_ignore_ascii_case(id))
    }

    pub(super) fn section(&self, position: usize) -> Option<&Section> {
        self.sections.get(position)
    }

    pub(super) fn sections_of<'a>(&'a self, topic: &'a str) -> impl Iterator<Item = &'a Section> {
        self.sections
            .iter()
            .filter(move |section| section.topic == topic)
    }

    /// The section of `topic` whose heading is `heading`, ignoring case and leading `#`s, or
    /// whose GitHub anchor is `heading` (`text-buffer-editors` for "Text buffer editors").
    pub(super) fn find_heading(&self, topic: &str, heading: &str) -> Option<&Section> {
        let wanted = heading.trim_start_matches('#').trim();
        let in_topic = || {
            self.sections
                .iter()
                .filter(|section| section.topic == topic)
        };
        in_topic()
            .find(|section| section.heading.eq_ignore_ascii_case(wanted))
            .or_else(|| {
                let wanted = wanted.to_lowercase();
                in_topic().find(|section| anchor_of(&section.heading) == wanted)
            })
    }

    /// Positions of the sections matching `query`, best first. Ties keep the reading order.
    pub(super) fn rank(&self, query: &str) -> Vec<usize> {
        let words = query_words(query);
        if words.is_empty() {
            return Vec::new();
        }
        let phrase = query.trim().to_lowercase();
        let mut scored: Vec<(u32, usize)> = self
            .sections
            .iter()
            .enumerate()
            .filter_map(|(position, section)| {
                let score = section.score(&words, &phrase);
                (score > 0).then_some((score, position))
            })
            .collect();
        scored.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
        scored.into_iter().map(|(_, position)| position).collect()
    }
}

/// GitHub's anchor for a heading: lowercase, spaces as `-`, other punctuation removed.
pub(super) fn anchor_of(heading: &str) -> String {
    heading
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// A heading line: its level and text, or `None` for other lines.
fn heading_of(line: &str) -> Option<(usize, &str)> {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line.get(hashes..)?;
    rest.starts_with(' ')
        .then(|| (hashes, rest.trim()))
        .filter(|(_, text)| !text.is_empty())
}

/// Byte offset, level, and text of every heading outside fenced code blocks.
fn headings(markdown: &str) -> Vec<(usize, usize, &str)> {
    let mut found = Vec::new();
    let mut in_fence = false;
    let mut offset = 0;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_end();
        if trimmed.trim_start().starts_with("```") || trimmed.trim_start().starts_with("~~~") {
            in_fence = !in_fence;
        } else if !in_fence && let Some((level, text)) = heading_of(trimmed) {
            found.push((offset, level, text));
        }
        offset += line.len();
    }
    found
}

fn split_sections(topic: &DocTopic) -> Vec<Section> {
    let markdown = topic.markdown;
    let found = headings(markdown);
    let title = found
        .iter()
        .find(|(_, level, _)| *level == 1)
        .map_or(topic.id, |(_, _, text)| *text);
    let title_words = text_words(title);
    let mut sections = Vec::new();
    for (position, &(start, level, text)) in found.iter().enumerate() {
        let later = found.get(position + 1..).unwrap_or_default();
        let own_end = later.first().map_or(markdown.len(), |(next, ..)| *next);
        // The title section stands for the whole file.
        let end = if level == 1 {
            markdown.len()
        } else {
            later
                .iter()
                .find(|(_, next_level, _)| *next_level <= level)
                .map_or(markdown.len(), |(next, ..)| *next)
        };
        let own_text = markdown
            .get(start..own_end)
            .map_or("", |own| own.split_once('\n').map_or("", |(_, body)| body));
        let heading = text.to_owned();
        sections.push(Section {
            topic: topic.id,
            markdown: markdown.get(start..end).unwrap_or_default(),
            own_text,
            heading_words: text_words(&heading),
            title_words: title_words.clone(),
            body_words: word_counts(own_text),
            heading_lower: heading.to_lowercase(),
            own_lower: own_text.to_lowercase(),
            heading,
        });
    }
    sections
}

/// Lowercase words of `text`: runs of letters, digits, and `_`, plus the parts of words joined
/// with `_` (`soft_wrap` also gives `soft` and `wrap`), with a plural `s` removed.
pub(super) fn text_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    for raw in text
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|raw| !raw.is_empty())
    {
        let lower = raw.to_lowercase();
        if lower.contains('_') {
            words.extend(
                lower
                    .split('_')
                    .filter(|part| part.chars().count() > 1)
                    .map(stem),
            );
        }
        let joined = lower.trim_matches('_');
        if !joined.is_empty() {
            words.push(stem(joined));
        }
    }
    words
}

/// Words of a query without stop words and single letters.
pub(super) fn query_words(query: &str) -> Vec<String> {
    let mut words: Vec<String> = text_words(query)
        .into_iter()
        .filter(|word| word.chars().count() > 1 && !STOP_WORDS.contains(&word.as_str()))
        .collect();
    words.dedup();
    words
}

/// Removes an English plural ending so `shortcuts` finds `shortcut`.
fn stem(word: &str) -> String {
    if word.chars().count() > 4
        && let Some(base) = word.strip_suffix("ies")
    {
        return format!("{base}y");
    }
    if word.chars().count() > 3
        && !word.ends_with("ss")
        && let Some(base) = word.strip_suffix('s')
    {
        return base.to_owned();
    }
    word.to_owned()
}

fn word_counts(text: &str) -> HashMap<String, u32> {
    let mut counts = HashMap::new();
    for word in text_words(text) {
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}

fn count(words: &[String], word: &str) -> u32 {
    u32::try_from(words.iter().filter(|candidate| *candidate == word).count()).unwrap_or(u32::MAX)
}

/// A line without list, quote, and table markers.
fn clean_line(line: &str) -> &str {
    line.trim()
        .trim_start_matches(['-', '*', '>', '|'])
        .trim_end_matches('|')
        .trim()
}

fn cut_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or(text).trim_end()),
        None => text.to_owned(),
    }
}
