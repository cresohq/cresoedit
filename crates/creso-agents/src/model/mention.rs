//! Files, folders, and saved skills the user picks from a list while writing a prompt.

use std::ops::Range;
use std::path::Path;

use super::ContextAttachment;

impl ContextAttachment {
    /// The attachment for a picked file or folder. `path` is absolute.
    #[must_use]
    pub fn for_path(path: &Path) -> Self {
        let label = path
            .file_name()
            .and_then(|name| name.to_str())
            .map_or_else(|| path.display().to_string(), ToOwned::to_owned);
        Self {
            label,
            path: path.to_path_buf(),
            line_range: None,
            snippet: None,
            image: None,
            prompt_skill: false,
            inline_range: None,
        }
    }

    /// The attachment for a saved skill, which the agent gets as `text`.
    #[must_use]
    pub const fn for_skill(label: String, text: String) -> Self {
        Self {
            label,
            path: std::path::PathBuf::new(),
            line_range: None,
            snippet: Some(text),
            image: None,
            prompt_skill: true,
            inline_range: None,
        }
    }

    /// The text that stands in the prompt for this attachment: `@` and its label on one line.
    #[must_use]
    pub fn inline_text(&self) -> String {
        let label: String = self
            .label
            .chars()
            .map(|ch| {
                if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
                    ' '
                } else {
                    ch
                }
            })
            .collect();
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        if label.is_empty() {
            String::from("@attachment")
        } else if label.starts_with('@') {
            label
        } else {
            format!("@{label}")
        }
    }
}

/// Puts attachments where the user wrote them.
///
/// Each one comes with the words that stand for it in `prompt`, such as `/review`. They are
/// replaced by the attachment's [`ContextAttachment::inline_text`], and its range points there.
/// One whose words are not in the prompt any more is attached to the whole prompt.
#[must_use]
pub fn place_mentions(
    prompt: &str,
    mentions: Vec<(String, ContextAttachment)>,
) -> (String, Vec<ContextAttachment>) {
    let mut taken: Vec<(Range<usize>, usize)> = Vec::new();
    // Longer words first: `@app/main.rs` must not be taken for `@app`.
    let mut order: Vec<(usize, &str)> = mentions
        .iter()
        .enumerate()
        .map(|(at, (words, _))| (at, words.as_str()))
        .collect();
    order.sort_by_key(|(_, words)| std::cmp::Reverse(words.len()));
    for (at, words) in order {
        let free = |range: &Range<usize>| {
            (taken.iter()).all(|(other, _)| other.end <= range.start || range.end <= other.start)
        };
        if let Some(range) = whole_words(prompt, words).find(free) {
            taken.push((range, at));
        }
    }
    taken.sort_by_key(|(range, _)| range.start);

    let mut attachments: Vec<ContextAttachment> =
        mentions.into_iter().map(|(_, chip)| chip).collect();
    let mut placed = String::with_capacity(prompt.len());
    let mut copied = 0;
    for (range, at) in taken {
        let Some(attachment) = attachments.get_mut(at) else {
            continue;
        };
        placed.push_str(prompt.get(copied..range.start).unwrap_or_default());
        let start = placed.len();
        placed.push_str(&attachment.inline_text());
        attachment.inline_range = Some((start, placed.len()));
        copied = range.end;
    }
    placed.push_str(prompt.get(copied..).unwrap_or_default());
    (placed, attachments)
}

/// Where `words` stand in `text` on their own, not as a part of a longer word or path.
fn whole_words<'a>(text: &'a str, words: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    text.match_indices(words)
        .filter(|(_, found)| !found.is_empty())
        .map(|(start, found)| start..start + found.len())
        .filter(|range| {
            let before = text.get(..range.start).unwrap_or_default();
            let after = text.get(range.end..).unwrap_or_default();
            before.chars().next_back().is_none_or(char::is_whitespace) && ends_word(after)
        })
}

/// Whether a word is over before `after`. A dot, comma, or colon may follow it, but not in the
/// middle of a name like `main.rs.bak`.
fn ends_word(after: &str) -> bool {
    let mut rest = after
        .trim_start_matches(['.', ',', ':', ';', '!', '?', ')'])
        .chars();
    let next = rest.next();
    next.is_none_or(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format_prompt_with_attachments;

    fn file(words: &str, path: &str) -> (String, ContextAttachment) {
        let chip = ContextAttachment::for_path(Path::new(path));
        (words.to_owned(), chip)
    }

    fn sent(prompt: &str, mentions: Vec<(String, ContextAttachment)>) -> String {
        let (prompt, attachments) = place_mentions(prompt, mentions);
        format_prompt_with_attachments(&prompt, &attachments)
    }

    #[test]
    fn mentions_stand_where_they_were_written() {
        let skill = || {
            let chip = ContextAttachment::for_skill("review (1 line)".into(), "Look twice.".into());
            (String::from("/review"), chip)
        };
        let main = || file("@main.rs", "/p/src/main.rs");
        for (prompt, mentions, wanted) in [
            (
                "Fix @main.rs, please",
                vec![main()],
                "Fix `/p/src/main.rs`, please",
            ),
            ("Prüfe @main.rs", vec![main()], "Prüfe `/p/src/main.rs`"),
            (
                "/review @main.rs",
                vec![main(), skill()],
                "Look twice. `/p/src/main.rs`",
            ),
            (
                "@app and @app/main.rs",
                vec![
                    file("@app", "/p/app"),
                    file("@app/main.rs", "/p/app/main.rs"),
                ],
                "`/p/app` and `/p/app/main.rs`",
            ),
            (
                "@main.rs.bak me@main.rs",
                vec![main()],
                "Attached workspace context:\n- /p/src/main.rs\n\n@main.rs.bak me@main.rs",
            ),
            (
                "",
                vec![main()],
                "Attached workspace context:\n- /p/src/main.rs\n",
            ),
        ] {
            assert_eq!(sent(prompt, mentions), wanted, "{prompt}");
        }
    }

    #[test]
    fn the_prompt_shows_the_same_words_as_on_the_computer() {
        let chip = ContextAttachment::for_skill("review\n(1 line)".into(), "Look.".into());
        let (prompt, attachments) = place_mentions("/review now", vec![("/review".into(), chip)]);
        assert_eq!(prompt, "@review (1 line) now");
        let range = attachments.first().and_then(|chip| chip.inline_range);
        assert_eq!(range, Some((0, "@review (1 line)".len())));
    }
}
