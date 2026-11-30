use std::path::PathBuf;

use crate::workspace::CresoWorkspace;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    text::TextView,
};
use gpui_kit::{App, ClipboardItem, Div, ParentElement, Styled, WeakEntity, Window, div, px};

/// Local file target extracted from an agent Markdown link (`path`, optional 1-based line/column).
#[derive(Debug, Clone, PartialEq, Eq)]
struct AgentFileLink {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
}

/// Opens a web URL or follows a linked local path from agent Markdown.
pub(crate) fn open_agent_markdown_link(
    ws: &WeakEntity<CresoWorkspace>,
    raw_url: &str,
    window: &Window,
    cx: &mut App,
) {
    let url = raw_url.trim();
    if url.is_empty() {
        return;
    }
    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
        cx.open_url(url);
        return;
    }
    if url.starts_with("www.") {
        cx.open_url(&format!("https://{url}"));
        return;
    }
    if let Some(target) = parse_agent_file_link(url) {
        let _ = ws.update(cx, |this, cx| {
            this.open_agent_linked_path(
                target.path,
                Some((target.line, target.column)),
                window,
                cx,
            );
        });
        return;
    }
    cx.open_url(url);
}

/// Parses agent chat file links such as `/repo/file.rs:42`, `file:///…#L10-L20`, or relative paths.
fn parse_agent_file_link(raw_url: &str) -> Option<AgentFileLink> {
    let url = raw_url.trim();
    if url.is_empty()
        || url.starts_with("http://")
        || url.starts_with("https://")
        || url.starts_with("mailto:")
        || url.starts_with("www.")
    {
        return None;
    }

    let (path_and_loc, frag_line, frag_column) = split_markdown_link_fragment(url);
    let path_source = if let Some(file_part) = path_and_loc.strip_prefix("file:") {
        decode_file_uri_path(file_part)?
    } else if path_and_loc.contains("://") {
        return None;
    } else {
        percent_decode_path(path_and_loc)
    };

    let (path, line_from_suffix, column_from_suffix) = split_path_line_column(&path_source);
    if path.is_empty() {
        return None;
    }

    let line = frag_line.unwrap_or(line_from_suffix);
    let column = frag_column.unwrap_or(column_from_suffix);
    Some(AgentFileLink {
        path: expand_user_path(path),
        line,
        column,
    })
}

fn split_markdown_link_fragment(url: &str) -> (&str, Option<usize>, Option<usize>) {
    let Some((before, fragment)) = url.split_once('#') else {
        return (url, None, None);
    };
    let trimmed = fragment.trim();
    if let Some(rest) = trimmed
        .strip_prefix('L')
        .or_else(|| trimmed.strip_prefix('l'))
    {
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if let Some(line) = rest.get(..end).and_then(|s| s.parse::<usize>().ok())
            && line > 0
        {
            return (before, Some(line), Some(1));
        }
    }
    if let Ok(line) = trimmed.parse::<usize>()
        && line > 0
    {
        return (before, Some(line), Some(1));
    }
    (before, None, None)
}

fn decode_file_uri_path(file_part: &str) -> Option<String> {
    // `file_part` is everything after the `file:` scheme.
    let path = if let Some(rest) = file_part.strip_prefix("//") {
        if rest.starts_with('/') {
            // `file:///absolute/path`
            rest.to_owned()
        } else if let Some(path) = rest.strip_prefix("localhost") {
            // `file://localhost/absolute/path`
            if path.is_empty() {
                String::from("/")
            } else {
                path.to_owned()
            }
        } else {
            // `file://hostname/absolute/path`
            let idx = rest.find('/')?;
            rest.get(idx..)?.to_owned()
        }
    } else if file_part.starts_with('/') {
        // `file:/absolute/path`
        file_part.to_owned()
    } else {
        format!("/{file_part}")
    };
    let decoded = percent_decode_path(&path);
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes.get(i) == Some(&b'%')
            && let (Some(h), Some(l)) = (
                bytes.get(i + 1).and_then(|b| from_hex_digit(*b)),
                bytes.get(i + 2).and_then(|b| from_hex_digit(*b)),
            )
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        if let Some(b) = bytes.get(i) {
            out.push(*b);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn from_hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn split_path_line_column(path: &str) -> (String, usize, usize) {
    if let Some((base, column_str)) = path.rsplit_once(':')
        && let Ok(column) = column_str.parse::<usize>()
        && column > 0
        && let Some((file, line_str)) = base.rsplit_once(':')
        && let Ok(line) = line_str.parse::<usize>()
        && line > 0
        && looks_like_filesystem_path(file)
    {
        return (file.to_owned(), line, column);
    }
    if let Some((file, line_str)) = path.rsplit_once(':')
        && let Ok(line) = line_str.parse::<usize>()
        && line > 0
        && looks_like_filesystem_path(file)
    {
        return (file.to_owned(), line, 1);
    }
    (path.to_owned(), 1, 1)
}

fn looks_like_filesystem_path(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    // Avoid treating a Windows drive letter (`C`) as a file path when stripping `:line`.
    if path.len() == 1 && path.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    path.contains('/')
        || path.contains('\\')
        || path.contains('.')
        || path.starts_with('~')
        || path.starts_with('.')
}

fn expand_user_path(path: String) -> PathBuf {
    if path == "~" {
        return dirs_home().unwrap_or_else(|| PathBuf::from(path));
    }
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = dirs_home()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

/// Selectable agent Markdown with clickable links and a 1-click Copy control on every fenced
/// code block (language label is preserved — gpui replaces the default lang badge when custom
/// code-block actions are set).
pub(super) fn agent_markdown_view(
    id: impl Into<gpui_kit::ElementId>,
    markdown: impl Into<gpui_kit::SharedString>,
    ws: &WeakEntity<CresoWorkspace>,
) -> TextView {
    let ws_links = ws.clone();
    let ws_copy = ws.clone();
    TextView::markdown(id, markdown)
        .selectable(true)
        .on_link_click(move |url, _, window, cx| {
            open_agent_markdown_link(&ws_links, url.as_ref(), window, cx);
        })
        .code_block_actions(move |code_block, _, cx| {
            render_code_block_copy_actions(code_block, &ws_copy, cx)
        })
}

/// Corner actions for a fenced code block: language label + Copy button.
fn render_code_block_copy_actions(
    code_block: &CodeBlock,
    ws: &WeakEntity<CresoWorkspace>,
    cx: &App,
) -> Div {
    let code = code_block.code().to_string();
    let muted = cx.theme().muted_foreground;
    let ws = ws.clone();

    let mut row = div().flex().flex_row().items_center().gap_1();
    if let Some(lang) = code_block.lang().filter(|lang| !lang.is_empty()) {
        row = row.child(
            div()
                .text_xs()
                .line_height(px(16.))
                .text_color(muted)
                .child(lang),
        );
    }
    row.child(
        Button::new("copy")
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Copy).xsmall())
            .tooltip("Copy code")
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                let _ = ws.update(cx, |this, cx| {
                    this.set_info("Copied code to clipboard.");
                    cx.notify();
                });
            }),
    )
}

/// Converts bare `http://`, `https://`, and `www.` URLs outside code blocks/inline code/existing
/// Markdown links into explicit autolinks so `localhost` and plain URLs are always clickable.
pub(crate) fn linkify_markdown_urls(input: &str) -> String {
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
            && let Some(kind) = bare_url_prefix(rest)
        {
            let prev = i.checked_sub(1).and_then(|p| bytes.get(p)).copied();
            let already_linked = matches!(prev, Some(b'<' | b'(' | b'"' | b'\'' | b'='));
            if !already_linked {
                let end = scan_url_end(rest);
                if let Some(url) = rest.get(..end)
                    && url.len() > kind.min_len()
                {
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
                    i += end;
                    continue;
                }
            }
        }
        if let Some(ch) = line.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
}

#[derive(Clone, Copy)]
enum BareUrlKind {
    Http,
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
    use std::path::PathBuf;

    use super::{AgentFileLink, linkify_markdown_urls, parse_agent_file_link};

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
    fn parses_agent_file_links_with_line_column_and_file_uris() {
        assert_eq!(
            parse_agent_file_link("/Users/dev/cresoedit/README.md:42"),
            Some(AgentFileLink {
                path: PathBuf::from("/Users/dev/cresoedit/README.md"),
                line: 42,
                column: 1,
            })
        );
        assert_eq!(
            parse_agent_file_link("crates/creso-ui/src/lib.rs:10:5"),
            Some(AgentFileLink {
                path: PathBuf::from("crates/creso-ui/src/lib.rs"),
                line: 10,
                column: 5,
            })
        );
        assert_eq!(
            parse_agent_file_link(
                "file:///Users/dev/cresoedit/crates/creso-agents/src/model.rs#L781-L838"
            ),
            Some(AgentFileLink {
                path: PathBuf::from("/Users/dev/cresoedit/crates/creso-agents/src/model.rs"),
                line: 781,
                column: 1,
            })
        );
        assert_eq!(
            parse_agent_file_link("file://localhost/Users/dev/cresoedit/scripts/bundle-macos.sh"),
            Some(AgentFileLink {
                path: PathBuf::from("/Users/dev/cresoedit/scripts/bundle-macos.sh"),
                line: 1,
                column: 1,
            })
        );
        assert_eq!(
            parse_agent_file_link("file:///tmp/my%20file.rs"),
            Some(AgentFileLink {
                path: PathBuf::from("/tmp/my file.rs"),
                line: 1,
                column: 1,
            })
        );
        assert_eq!(parse_agent_file_link("https://example.com/file.rs"), None);
        assert_eq!(parse_agent_file_link("www.example.com/file.rs"), None);
    }
}
