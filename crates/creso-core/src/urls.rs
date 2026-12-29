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
        let lo =
            line.floor_char_boundary(rel_offset.saturating_sub(MAX_LOCAL_URL_SCAN_WINDOW_BYTES));
        let hi =
            line.ceil_char_boundary(rel_offset.saturating_add(MAX_LOCAL_URL_SCAN_WINDOW_BYTES));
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
    let cap = after_bracket.floor_char_boundary(MAX_MARKDOWN_LINK_LABEL_BYTES);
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
        BareUrlKind::Http => Some(encode_url(trimmed)),
        BareUrlKind::Www => Some(encode_url(&format!("https://{trimmed}"))),
    }
}

/// Percent-encodes what a strict URL parser rejects but people write (`/wiki/Österreich`,
/// `?a[]=1`, `/{id}`), as browsers do. Escapes that are already valid stay as they are.
fn encode_url(url: &str) -> String {
    let host_start = url.find("://").map_or(0, |scheme_end| scheme_end + 3);
    let host_end = url
        .get(host_start..)
        .and_then(|rest| rest.find(['/', '?', '#']))
        .map_or(url.len(), |len| host_start + len);
    let mut encoded = String::with_capacity(url.len());
    let mut in_fragment = false;
    for (index, ch) in url.char_indices() {
        let keep = match ch {
            '%' => url
                .as_bytes()
                .get(index + 1..index + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)),
            // Only an IPv6 host may contain brackets.
            '[' | ']' => index < host_end,
            '#' => !std::mem::replace(&mut in_fragment, true),
            _ => ch.is_ascii_alphanumeric() || "-._~:/?@!$&'()*+,;=".contains(ch),
        };
        if keep {
            encoded.push(ch);
        } else {
            for byte in ch.encode_utf8(&mut [0; 4]).bytes() {
                encoded.push('%');
                encoded.extend(
                    [byte >> 4, byte & 0xF]
                        .into_iter()
                        .filter_map(|digit| char::from_digit(digit.into(), 16))
                        .map(|digit| digit.to_ascii_uppercase()),
                );
            }
        }
    }
    encoded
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

/// Returns the URL at the start of `rest`, excluding trailing prose punctuation and the
/// Markdown emphasis markers around it (`**https://example.com**`).
#[must_use]
pub fn scan_bare_url(rest: &str) -> Option<(BareUrlKind, &str)> {
    let kind = bare_url_prefix(rest)?;
    let url = rest.get(..scan_url_end(rest))?;
    (url.len() > kind.min_len()).then_some((kind, url))
}

fn scan_url_end(rest: &str) -> usize {
    // `|` separates table cells and the parts of a Jira link, `\` starts an escape in a string.
    let mut end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`' | '|' | '\\'))
        .unwrap_or(rest.len());
    // A closing `**` ends the URL even when text follows, as in `**https://a.test**/b`.
    if let Some(bold_end) = rest.get(..end).and_then(|url| url.find("**")) {
        end = bold_end;
    }
    while end > 0 {
        let Some(slice) = rest.get(..end) else {
            break;
        };
        let Some(last) = slice.chars().next_back() else {
            break;
        };
        let strip = matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '*' | '_' | '~')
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
mod tests;
