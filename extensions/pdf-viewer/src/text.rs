//! Text layer assembly (PDFium's UTF-16 units to Unicode scalars) and search over it.

use creso_extension_api::paged::{SearchHit, TextChar};

/// One character as PDFium reports it, with its box already in displayed space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RawChar {
    /// UTF-16 unit or scalar value.
    pub(crate) value: u32,
    /// Whether PDFium inserted it (spaces and line breaks between words).
    pub(crate) generated: bool,
    /// Displayed box.
    pub(crate) rect: Option<[f32; 4]>,
}

/// Builds the protocol's `chars`: surrogate pairs become one entry, generated separators stay
/// only where they separate words (without a box), and `\r\n` becomes one `\n`.
pub(crate) fn assemble(raw: impl IntoIterator<Item = RawChar>) -> Vec<TextChar> {
    let mut chars: Vec<TextChar> = Vec::new();
    let mut pending_high: Option<(u32, Option<[f32; 4]>)> = None;
    for entry in raw {
        if let Some((high, rect)) = pending_high.take() {
            if (0xDC00..=0xDFFF).contains(&entry.value) {
                let scalar = 0x10000 + ((high - 0xD800) << 10) + (entry.value - 0xDC00);
                let c = char::from_u32(scalar).unwrap_or(char::REPLACEMENT_CHARACTER);
                chars.push(TextChar {
                    c,
                    rect: union(rect, entry.rect),
                });
                continue;
            }
            chars.push(TextChar {
                c: char::REPLACEMENT_CHARACTER,
                rect,
            });
        }
        if (0xD800..=0xDBFF).contains(&entry.value) {
            pending_high = Some((entry.value, entry.rect));
            continue;
        }
        let c = char::from_u32(entry.value).unwrap_or(char::REPLACEMENT_CHARACTER);
        if entry.generated {
            let separator = match c {
                '\r' => continue,
                '\n' => '\n',
                c if c.is_whitespace() => ' ',
                // Generated hyphens and similar keep their place without a box.
                c => {
                    chars.push(TextChar { c, rect: None });
                    continue;
                }
            };
            let separates = chars.last().is_some_and(|last| !last.c.is_whitespace());
            if separates {
                chars.push(TextChar {
                    c: separator,
                    rect: None,
                });
            } else if separator == '\n'
                && let Some(last) = chars.last_mut().filter(|last| last.rect.is_none())
            {
                // A generated line break wins over a generated space before it.
                last.c = '\n';
            }
            continue;
        }
        chars.push(TextChar {
            c,
            rect: entry.rect,
        });
    }
    if let Some((_, rect)) = pending_high {
        chars.push(TextChar {
            c: char::REPLACEMENT_CHARACTER,
            rect,
        });
    }
    chars
}

fn union(a: Option<[f32; 4]>, b: Option<[f32; 4]>) -> Option<[f32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (a, b) => a.or(b),
    }
}

/// Folds a character for comparison: whitespace is one class, case optionally ignored.
fn fold(c: char, match_case: bool) -> char {
    if c.is_whitespace() {
        ' '
    } else if match_case {
        c
    } else {
        let mut lower = c.to_lowercase();
        match (lower.next(), lower.next()) {
            (Some(single), None) => single,
            _ => c,
        }
    }
}

/// Finds non-overlapping matches of `query` in one page's `chars`.
pub(crate) fn find(chars: &[TextChar], page: u32, query: &str, match_case: bool) -> Vec<SearchHit> {
    let needle: Vec<char> = query.chars().map(|c| fold(c, match_case)).collect();
    let hay: Vec<char> = chars
        .iter()
        .map(|entry| fold(entry.c, match_case))
        .collect();
    let mut hits = Vec::new();
    if needle.is_empty() || needle.len() > hay.len() {
        return hits;
    }
    let mut start = 0;
    while let Some(window) = hay.get(start..start + needle.len()) {
        if window == needle.as_slice() {
            hits.push(SearchHit {
                page,
                start: u32::try_from(start).unwrap_or(u32::MAX),
                len: u32::try_from(needle.len()).unwrap_or(u32::MAX),
            });
            start += needle.len();
        } else {
            start += 1;
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn raw(value: u32, generated: bool) -> RawChar {
        RawChar {
            value,
            generated,
            rect: if generated {
                None
            } else {
                Some([0.0, 0.0, 1.0, 1.0])
            },
        }
    }

    fn text(chars: &[TextChar]) -> String {
        chars.iter().map(|entry| entry.c).collect()
    }

    #[test]
    fn surrogate_pairs_and_generated_separators_are_normalized() {
        let chars = assemble([
            raw('a' as u32, false),
            raw(' ' as u32, true),
            raw('\r' as u32, true),
            raw('\n' as u32, true),
            raw(0xD83D, false),
            raw(0xDE00, false),
            raw(' ' as u32, false),
            raw(' ' as u32, true),
            raw('b' as u32, false),
        ]);
        assert_eq!(text(&chars), "a\n😀 b");
        assert_eq!(chars.get(1).and_then(|entry| entry.rect), None);
        assert!(chars.get(2).is_some_and(|entry| entry.rect.is_some()));
        assert_eq!(text(&assemble([raw(0xD800, false)])), "\u{FFFD}");
        assert_eq!(text(&assemble([raw(' ' as u32, true)])), "");
    }

    #[test]
    fn search_indexes_chars_and_honors_case_and_whitespace() {
        let chars = assemble(
            "Hello world\nhello"
                .chars()
                .map(|c| raw(c as u32, c == '\n')),
        );
        let hits = find(&chars, 4, "hello", false);
        assert_eq!(
            hits,
            vec![
                SearchHit {
                    page: 4,
                    start: 0,
                    len: 5
                },
                SearchHit {
                    page: 4,
                    start: 12,
                    len: 5
                }
            ]
        );
        assert_eq!(find(&chars, 0, "hello", true).len(), 1);
        assert_eq!(find(&chars, 0, "world hello", false).len(), 1);
        assert_eq!(find(&chars, 0, "", false), Vec::new());
        assert_eq!(
            find(
                &assemble("aaaa".chars().map(|c| raw(c as u32, false))),
                0,
                "aa",
                false
            )
            .len(),
            2
        );
    }
}
