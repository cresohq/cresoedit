//! Converts plain URLs to Markdown autolinks.

use creso_core::urls::{BareUrlKind, scan_bare_url};

/// Converts bare `http://`, `https://`, and `www.` URLs outside code blocks/inline code/existing
/// Markdown links into explicit autolinks so `localhost` and plain URLs are always clickable.
pub fn linkify_markdown_urls(input: &str) -> String {
    if !input.contains("http://") && !input.contains("https://") && !input.contains("www.") {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len() + 32);
    let mut in_fence = false;
    for (idx, line) in input.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
        } else {
            linkify_inline_line(line, &mut out);
        }
    }
    out
}

fn linkify_inline_line(line: &str, out: &mut String) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_code = false;
    while i < bytes.len() {
        if bytes.get(i) == Some(&b'`') {
            in_code = !in_code;
            out.push('`');
            i += 1;
            continue;
        }
        if !in_code
            && let Some(rest) = line.get(i..)
            && let Some((kind, url)) = scan_bare_url(rest)
        {
            // Consume protected URLs whole so the www. inside https://www. isn't linked again.
            if matches!(
                i.checked_sub(1).and_then(|p| bytes.get(p)),
                Some(b'<' | b'(' | b'"' | b'\'' | b'=')
            ) {
                out.push_str(url);
                i += url.len();
                continue;
            }
            match kind {
                BareUrlKind::Http => {
                    out.push('<');
                    out.push_str(url);
                    out.push('>');
                }
                BareUrlKind::Www => {
                    out.push('[');
                    out.push_str(url);
                    out.push_str("](https://");
                    out.push_str(url);
                    out.push(')');
                }
            }
            i += url.len();
            continue;
        }
        if let Some(ch) = line.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::linkify_markdown_urls;

    #[test]
    fn preserves_www_destinations_and_still_links_following_bare_urls() {
        let links = "### 1. [Name](https://www.example.org/about/)\n\n[Article](https://www.example.org/blog/worktrees/) and <http://www.example.org>";
        assert_eq!(
            linkify_markdown_urls(&format!("{links} www.example.net")),
            format!("{links} [www.example.net](https://www.example.net)")
        );
    }

    #[test]
    fn linkifies_localhost_and_bare_urls_while_preserving_code_and_markdown_links() {
        assert_eq!(
            linkify_markdown_urls("Open http://localhost:3000/app."),
            "Open <http://localhost:3000/app>."
        );
        assert_eq!(
            linkify_markdown_urls("See [docs](https://example.com) and `https://code.local`"),
            "See [docs](https://example.com) and `https://code.local`"
        );
        assert_eq!(
            linkify_markdown_urls("Visit www.example.com/path!"),
            "Visit [www.example.com/path](https://www.example.com/path)!"
        );
    }

    #[test]
    fn keeps_emphasis_markers_outside_the_link() {
        assert_eq!(
            linkify_markdown_urls("Open **http://localhost:4797** or *www.example.com*."),
            "Open **<http://localhost:4797>** or *[www.example.com](https://www.example.com)*."
        );
    }
}
