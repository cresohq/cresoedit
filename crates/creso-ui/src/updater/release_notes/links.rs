//! Turns GitHub references in the release notes into links, as GitHub does on the release page.
//!
//! The changelog keeps plain `@login` and `#123` so GitHub notifies the people it credits;
//! the in-app dialog renders plain Markdown, so the links are added only for display.

const GITHUB: &str = "https://github.com";
const ISSUES: &str = "https://github.com/cresohq/cresoedit/issues";
/// GitHub logins are at most 39 characters.
const MAX_LOGIN_LEN: usize = 39;

/// Links `@login` to the GitHub profile and `#123` to the issue or pull request.
/// Code spans, fenced code blocks, existing links, and autolinks stay as they are.
pub(super) fn link_github_refs(notes: &str) -> String {
    let mut out = String::with_capacity(notes.len() + 64);
    let mut in_fence = false;
    for line in notes.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            out.push_str(line);
        } else if in_fence {
            out.push_str(line);
        } else {
            link_line(line, &mut out);
        }
    }
    out
}

fn link_line(line: &str, out: &mut String) {
    let mut rest = line;
    let mut prev: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let verbatim = match c {
            '`' => Some(code_span_len(rest)),
            '[' => markdown_link_len(rest),
            '<' => autolink_len(rest),
            _ => None,
        };
        if let Some(len) = verbatim {
            let (taken, tail) = rest.split_at(len);
            out.push_str(taken);
            prev = taken.chars().last();
            rest = tail;
            continue;
        }
        if starts_word(prev) {
            let linked = match c {
                '@' => login_len(&rest[1..]).map(|len| {
                    let login = &rest[1..=len];
                    (len + 1, format!("[@{login}]({GITHUB}/{login})"))
                }),
                '#' => issue_len(&rest[1..]).map(|len| {
                    let number = &rest[1..=len];
                    (len + 1, format!("[#{number}]({ISSUES}/{number})"))
                }),
                _ => None,
            };
            if let Some((len, link)) = linked {
                out.push_str(&link);
                prev = rest[..len].chars().last();
                rest = &rest[len..];
                continue;
            }
        }
        out.push(c);
        prev = Some(c);
        rest = &rest[c.len_utf8()..];
    }
}

/// A reference starts a word: at the line start, after whitespace, or after opening
/// punctuation and emphasis markers. Rules out e-mail addresses, URLs, and anchors.
fn starts_word(prev: Option<char>) -> bool {
    prev.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '*' | '_' | '~' | '"' | '\''))
}

/// Length of a code span starting at `text`, or of the backtick run when it never closes.
fn code_span_len(text: &str) -> usize {
    let ticks = text.len() - text.trim_start_matches('`').len();
    let fence = &text[..ticks];
    text[ticks..]
        .find(fence)
        .map_or(ticks, |end| ticks + end + ticks)
}

/// Length of an inline link `[text](url)` starting at `text`.
fn markdown_link_len(text: &str) -> Option<usize> {
    let label_end = text.find("](")?;
    let url_end = text[label_end + 2..].find(')')?;
    Some(label_end + 2 + url_end + 1)
}

/// Length of an autolink `<https://…>` starting at `text`.
fn autolink_len(text: &str) -> Option<usize> {
    if !text[1..].starts_with("http") {
        return None;
    }
    text.find('>').map(|end| end + 1)
}

/// Length of the GitHub login at the start of `text`, if the reference ends there.
fn login_len(text: &str) -> Option<usize> {
    let len = text
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    let login = &text[..len];
    let valid =
        (1..=MAX_LOGIN_LEN).contains(&len) && !login.starts_with('-') && !login.ends_with('-');
    (valid && ends_reference(&text[len..])).then_some(len)
}

/// Length of the issue number at the start of `text`, if the reference ends there.
fn issue_len(text: &str) -> Option<usize> {
    let len = text.bytes().take_while(u8::is_ascii_digit).count();
    (len > 0 && ends_reference(&text[len..])).then_some(len)
}

/// Rules out package names (`@scope/name`), domains (`@host.example`), and longer words.
fn ends_reference(after: &str) -> bool {
    let mut chars = after.chars();
    match chars.next() {
        None => true,
        Some('.') => !chars.next().is_some_and(char::is_alphanumeric),
        Some(c) => !(c.is_alphanumeric() || matches!(c, '_' | '/' | '@' | '-')),
    }
}

#[cfg(test)]
mod tests {
    use super::link_github_refs;

    #[test]
    fn links_credited_logins_and_issue_numbers() {
        assert_eq!(
            link_github_refs("- Fixed. Thanks @xmha97 for reporting (#583).\n"),
            "- Fixed. Thanks [@xmha97](https://github.com/xmha97) for reporting \
             ([#583](https://github.com/cresohq/cresoedit/issues/583)).\n"
        );
        assert_eq!(
            link_github_refs("- Thanks to @a-b, **@c**, and @d!"),
            "- Thanks to [@a-b](https://github.com/a-b), **[@c](https://github.com/c)**, \
             and [@d](https://github.com/d)!"
        );
    }

    #[test]
    fn leaves_code_links_addresses_and_packages_alone() {
        let unchanged = [
            "Run `npx @modelcontextprotocol/server-postgres` or `#141`.",
            "```\n@here #1\n```\n",
            "See [#583](https://example.com/#12) and <https://x.dev/@me#3>.",
            "Mail hello@creso.dev, type `user@host`, read releasing.md#release.",
            "Use @types/node, @x.com, @-bad, @bad-, and issue#4 or #12a.",
            "### Highlights\n\n&#123; ✓ @",
        ];
        for text in unchanged {
            assert_eq!(link_github_refs(text), text);
        }
    }

    #[test]
    fn keeps_unicode_and_unclosed_markers_intact() {
        assert_eq!(
            link_github_refs("Größe → `open [x( <y #7"),
            "Größe → `open [x( <y [#7](https://github.com/cresohq/cresoedit/issues/7)"
        );
    }
}
