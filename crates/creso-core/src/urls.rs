//! Detect clickable `http(s)` / `www.` URLs in editor buffers.

use std::ops::Range;

/// A URL found in a buffer, ready to open in the system browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedUrl {
    /// Byte range of the clickable span in the full buffer text.
    pub range: Range<usize>,
    /// Normalized absolute URL (`www.` becomes `https://www.`).
    pub open_url: String,
}

/// Maximum Markdown link label length scanned after `[` so unclosed brackets on huge lines
/// stay O(N) instead of O(N²).
const MAX_MARKDOWN_LINK_LABEL_BYTES: usize = 512;

/// Maximum window radius scanned around `offset` for single-line hover/click URL checks.
const MAX_LOCAL_URL_SCAN_WINDOW_BYTES: usize = 2_048;

/// Finds every clickable URL in `text` (bare, Markdown, and `<>` autolinks).
#[must_use]
pub fn find_urls(text: &str) -> Vec<DetectedUrl> {
    find_urls_capped(text, usize::MAX)
}

/// Finds up to `max_urls` clickable URLs in `text` (bare, Markdown, and `<>` autolinks).
#[must_use]
pub fn find_urls_capped(text: &str, max_urls: usize) -> Vec<DetectedUrl> {
    if max_urls == 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut line_start = 0usize;
    for line in text.split('\n') {
        let remaining = max_urls.saturating_sub(found.len());
        if remaining == 0 {
            break;
        }
        find_urls_in_line_into(line, line_start, remaining, &mut found);
        line_start = line_start.saturating_add(line.len()).saturating_add(1);
    }
    found
}

/// Finds a URL whose clickable span contains `offset` (byte index into `text`).
#[cfg(test)]
#[must_use]
fn url_at_offset(text: &str, offset: usize) -> Option<DetectedUrl> {
    if offset > text.len() {
        return None;
    }
    let line_start = text
        .get(..offset)
        .map_or(0, |before| before.rfind('\n').map_or(0, |i| i + 1));
    let line_end = text
        .get(offset..)
        .and_then(|after| after.find('\n'))
        .map_or(text.len(), |i| offset + i);
    let line = text.get(line_start..line_end)?;
    url_at_offset_in_line(line, line_start, offset)
}

/// Finds a URL whose clickable span contains `offset` (byte index into the buffer), scanning the
/// single line `line` whose first byte is `line_start` in the buffer.
///
/// On very long lines (>4 KiB), restricts scanning to a UTF-8-aligned window around `offset` so
/// pointer hovers stay O(1) even on 64 KB+ SQL dump lines.
#[must_use]
pub fn url_at_offset_in_line(line: &str, line_start: usize, offset: usize) -> Option<DetectedUrl> {
    if offset < line_start || offset > line_start + line.len() {
        return None;
    }
    let rel_offset = offset - line_start;
    let (window, window_start) = if line.len() > MAX_LOCAL_URL_SCAN_WINDOW_BYTES * 2 {
        let mut lo = rel_offset.saturating_sub(MAX_LOCAL_URL_SCAN_WINDOW_BYTES);
        while lo > 0 && !line.is_char_boundary(lo) {
            lo -= 1;
        }
        let mut hi = rel_offset
            .saturating_add(MAX_LOCAL_URL_SCAN_WINDOW_BYTES)
            .min(line.len());
        while hi < line.len() && !line.is_char_boundary(hi) {
            hi += 1;
        }
        let slice = line.get(lo..hi)?;
        (slice, line_start + lo)
    } else {
        (line, line_start)
    };
    let mut found = Vec::new();
    find_urls_in_line_into(window, window_start, usize::MAX, &mut found);
    found.into_iter().find(|url| {
        url.range.contains(&offset) || offset == url.range.start || offset == url.range.end
    })
}

fn find_urls_in_line_into(
    line: &str,
    line_start: usize,
    max_to_add: usize,
    found: &mut Vec<DetectedUrl>,
) {
    let limit = found.len().saturating_add(max_to_add);
    let mut i = 0;
    let bytes = line.as_bytes();
    while i < bytes.len() && found.len() < limit {
        if bytes.get(i) == Some(&b'[')
            && let Some(link) = parse_markdown_link(line, i)
        {
            let abs = (line_start + link.span.start)..(line_start + link.span.end);
            if let Some(open_url) = normalize_open_url(&link.href) {
                found.push(DetectedUrl {
                    range: abs,
                    open_url,
                });
            }
            i = link.span.end;
            continue;
        }
        if bytes.get(i) == Some(&b'<')
            && let Some(rest) = line.get(i + 1..)
            && let Some((_, href)) = scan_bare_url(rest)
        {
            let end = href.len();
            if rest.as_bytes().get(end) == Some(&b'>')
                && let Some(open_url) = normalize_open_url(href)
            {
                let abs = (line_start + i)..(line_start + i + 1 + end + 1);
                found.push(DetectedUrl {
                    range: abs,
                    open_url,
                });
                i += 1 + end + 1;
                continue;
            }
        }
        if let Some(rest) = line.get(i..)
            && let Some((_, href)) = scan_bare_url(rest)
        {
            let end = href.len();
            if let Some(open_url) = normalize_open_url(href) {
                let abs = (line_start + i)..(line_start + i + end);
                found.push(DetectedUrl {
                    range: abs,
                    open_url,
                });
                i += end;
                continue;
            }
        }
        i += line
            .get(i..)
            .and_then(|s| s.chars().next())
            .map_or(1, char::len_utf8);
    }
}

struct MarkdownLink {
    span: Range<usize>,
    href: String,
}

fn parse_markdown_link(line: &str, start: usize) -> Option<MarkdownLink> {
    let after_bracket = line.get(start + 1..)?;
    let search_cap = after_bracket.len().min(MAX_MARKDOWN_LINK_LABEL_BYTES);
    let mut cap = search_cap;
    while cap > 0 && !after_bracket.is_char_boundary(cap) {
        cap -= 1;
    }
    let label_window = after_bracket.get(..cap)?;
    let label_end = label_window.find(']')?;
    let after_label = after_bracket.get(label_end + 1..)?;
    if !after_label.starts_with('(') {
        return None;
    }
    let href_region = after_label.get(1..)?;
    let href_end = find_markdown_href_end(href_region)?;
    let raw_href = href_region.get(..href_end)?.trim();
    let href = raw_href
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(raw_href)
        .trim();
    if href.is_empty() || bare_url_prefix(href).is_none() {
        return None;
    }
    let span_end = start + 1 + label_end + 1 + 1 + href_end + 1;
    Some(MarkdownLink {
        span: start..span_end,
        href: href.to_owned(),
    })
}

fn find_markdown_href_end(href_region: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, ch) in href_region.char_indices() {
        match ch {
            '(' => depth = depth.saturating_add(1),
            ')' if depth == 0 => return Some(idx),
            ')' => depth = depth.saturating_sub(1),
            '\n' => return None,
            _ => {}
        }
    }
    None
}

fn normalize_open_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    match bare_url_prefix(trimmed)? {
        BareUrlKind::Http => Some(trimmed.to_owned()),
        BareUrlKind::Www => Some(format!("https://{trimmed}")),
    }
}

/// Prefix of a bare URL, used to choose its Markdown representation.
#[derive(Debug, Clone, Copy)]
pub enum BareUrlKind {
    /// An explicit HTTP or HTTPS scheme.
    Http,
    /// A www. address without a scheme.
    Www,
}

impl BareUrlKind {
    const fn min_len(self) -> usize {
        match self {
            Self::Http => 8,
            Self::Www => 5,
        }
    }
}

fn bare_url_prefix(rest: &str) -> Option<BareUrlKind> {
    if rest.starts_with("https://") || rest.starts_with("http://") {
        Some(BareUrlKind::Http)
    } else if rest.starts_with("www.") {
        Some(BareUrlKind::Www)
    } else {
        None
    }
}

/// Returns the URL at the start of `rest`, excluding trailing prose punctuation.
#[must_use]
pub fn scan_bare_url(rest: &str) -> Option<(BareUrlKind, &str)> {
    let kind = bare_url_prefix(rest)?;
    let url = rest.get(..scan_url_end(rest))?;
    (url.len() > kind.min_len()).then_some((kind, url))
}

fn scan_url_end(rest: &str) -> usize {
    let mut end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
        .unwrap_or(rest.len());
    while end > 0 {
        let Some(slice) = rest.get(..end) else {
            break;
        };
        let Some(last) = slice.chars().next_back() else {
            break;
        };
        let strip = matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
            || (last == ')' && slice.matches('(').count() < slice.matches(')').count())
            || (last == ']' && slice.matches('[').count() < slice.matches(']').count());
        if strip {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{DetectedUrl, find_urls, url_at_offset};

    fn require_url(text: &str, needle: &str) -> Result<DetectedUrl, Box<dyn Error>> {
        let at = text
            .find(needle)
            .ok_or_else(|| format!("missing fixture offset for {needle}"))?;
        url_at_offset(text, at).ok_or_else(|| format!("expected url at {needle}").into())
    }

    #[test]
    fn detects_bare_http_and_www_urls() -> Result<(), Box<dyn Error>> {
        let text = "See https://example.com/path. and www.cresohq.com/app!";
        let http = require_url(text, "example")?;
        assert_eq!(
            http,
            DetectedUrl {
                range: 4..28,
                open_url: "https://example.com/path".into(),
            }
        );
        let www = require_url(text, "cresohq")?;
        assert_eq!(www.open_url, "https://www.cresohq.com/app");
        assert_eq!(&text[www.range], "www.cresohq.com/app");
        Ok(())
    }

    #[test]
    fn detects_markdown_links_and_autolinks() -> Result<(), Box<dyn Error>> {
        let text = "Read [docs](https://example.com/a) or <http://localhost:3000>.";
        let labeled = require_url(text, "docs")?;
        assert_eq!(labeled.open_url, "https://example.com/a");
        assert_eq!(&text[labeled.range], "[docs](https://example.com/a)");

        let auto = require_url(text, "localhost")?;
        assert_eq!(auto.open_url, "http://localhost:3000");
        assert_eq!(&text[auto.range], "<http://localhost:3000>");
        Ok(())
    }

    #[test]
    fn ignores_non_urls_and_finds_all_urls() {
        assert!(url_at_offset("no links here", 3).is_none());
        assert!(url_at_offset("email not.a.url", 2).is_none());
        let all = find_urls("a https://one.test\nwww.two.test/x");
        assert_eq!(all.len(), 2);
        assert_eq!(
            all.first().map(|url| url.open_url.as_str()),
            Some("https://one.test")
        );
        assert_eq!(
            all.get(1).map(|url| url.open_url.as_str()),
            Some("https://www.two.test/x")
        );
    }

    #[test]
    fn finds_url_on_later_lines() -> Result<(), Box<dyn Error>> {
        let text = "intro\nvisit https://a.test/x\n";
        let hit = require_url(text, "a.test")?;
        assert_eq!(hit.open_url, "https://a.test/x");
        Ok(())
    }

    #[test]
    fn caps_url_detection_and_stays_fast_on_unclosed_brackets() {
        let many = "https://example.test/item\n".repeat(100);
        assert_eq!(super::find_urls_capped(&many, 7).len(), 7);
        assert_eq!(super::find_urls_capped(&many, 0), Vec::new());

        let brackets = "[".repeat(40_000);
        assert_eq!(find_urls(&brackets), Vec::new());
    }

    #[test]
    fn local_line_window_finds_url_on_very_long_utf8_line() -> Result<(), Box<dyn Error>> {
        let pad = "ä".repeat(12_000);
        let line = format!("{pad} https://long.example/path {pad}");
        let offset = line
            .find("long.example")
            .ok_or_else(|| "missing long.example".to_owned())?;
        let hit = super::url_at_offset_in_line(&line, 100, 100 + offset)
            .ok_or_else(|| "expected url inside long line".to_owned())?;
        assert_eq!(hit.open_url, "https://long.example/path");
        Ok(())
    }
}
