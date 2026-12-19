//! Minimal scanner for `firewalld` zone XML files.
//!
//! Only `<port>` elements that are direct children of the root `<zone>` element open a port for
//! every source. Ports inside comments, CDATA sections, rich rules (`<rule>`), or other nested
//! elements do not count.

use super::detect::port_spec_matches;

/// Markup whose content is not part of the element tree, as `(prefix, terminator)`.
/// `<!--` and `<![CDATA[` must come before the generic `<!` declaration.
const SKIPPED_MARKUP: [(&str, &str); 4] = [
    ("<!--", "-->"),
    ("<![CDATA[", "]]>"),
    ("<?", "?>"),
    ("<!", ">"),
];

/// Returns `true` when the zone XML has an active, direct `<zone><port …/></zone>` entry that
/// allows TCP traffic on `port`.
pub(super) fn zone_xml_allows_tcp_port(xml: &str, port: u16) -> bool {
    let mut open: Vec<&str> = Vec::new();
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        rest = rest.get(lt..).unwrap_or_default();
        let skipped = SKIPPED_MARKUP
            .iter()
            .find(|(prefix, _)| rest.starts_with(prefix))
            .map(|(prefix, terminator)| skip_past(rest, prefix, terminator));
        if let Some(next) = skipped {
            // An unterminated comment or declaration hides everything after it.
            let Some(next) = next else {
                return false;
            };
            rest = rest.get(next..).unwrap_or_default();
            continue;
        }

        let Some(end) = find_tag_end(rest) else {
            return false;
        };
        let inner = rest.get(1..end).unwrap_or_default();
        rest = rest.get(end.saturating_add(1)..).unwrap_or_default();

        if let Some(closing) = inner.strip_prefix('/') {
            let name = closing.trim();
            if let Some(pos) = open.iter().rposition(|open_name| *open_name == name) {
                open.truncate(pos);
            }
            continue;
        }

        let self_closing = inner.trim_end().ends_with('/');
        let body = inner.trim_end().trim_end_matches('/');
        let name_end = body.find(char::is_whitespace).unwrap_or(body.len());
        let name = body.get(..name_end).unwrap_or_default();
        let attrs = body.get(name_end..).unwrap_or_default();

        if name == "port"
            && matches!(open.as_slice(), ["zone"])
            && port_element_allows_tcp(attrs, port)
        {
            return true;
        }
        if !self_closing {
            open.push(name);
        }
    }
    false
}

/// Byte offset just past `terminator`, searched after `prefix` at the start of `rest`.
fn skip_past(rest: &str, prefix: &str, terminator: &str) -> Option<usize> {
    let body = rest.get(prefix.len()..)?;
    let end = body.find(terminator)?;
    Some(
        prefix
            .len()
            .saturating_add(end)
            .saturating_add(terminator.len()),
    )
}

/// Index of the `>` that ends the tag starting at `tag[0]`, ignoring `>` inside quoted values.
fn find_tag_end(tag: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (idx, ch) in tag.char_indices() {
        match (quote, ch) {
            (Some(open), _) if ch == open => quote = None,
            (None, '"' | '\'') => quote = Some(ch),
            (None, '>') => return Some(idx),
            _ => {}
        }
    }
    None
}

fn port_element_allows_tcp(attrs: &str, port: u16) -> bool {
    let mut protocol = None;
    let mut port_spec = None;
    for (name, value) in parse_attrs(attrs) {
        match name {
            "protocol" => protocol = Some(value),
            "port" => port_spec = Some(value),
            _ => {}
        }
    }
    protocol.is_some_and(|p| p.trim().eq_ignore_ascii_case("tcp"))
        && port_spec.is_some_and(|spec| port_spec_matches(spec, port, '-'))
}

/// Parses `name="value"` / `name='value'` pairs; stops at the first malformed attribute.
fn parse_attrs(attrs: &str) -> Vec<(&str, &str)> {
    let mut pairs = Vec::new();
    let mut rest = attrs.trim_start();
    while !rest.is_empty() {
        let Some((name, after_name)) = rest.split_once('=') else {
            break;
        };
        let after_eq = after_name.trim_start();
        let Some(quote) = after_eq.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            break;
        };
        let value_and_rest = after_eq.get(1..).unwrap_or_default();
        let Some((value, tail)) = value_and_rest.split_once(quote) else {
            break;
        };
        pairs.push((name.trim(), value));
        rest = tail.trim_start();
    }
    pairs
}
