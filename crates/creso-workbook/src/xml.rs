//! Small helpers for reading XML parts with byte positions and patching single tags.

use std::borrow::Cow;
use std::ops::Range;

use quick_xml::Reader;
use quick_xml::events::{BytesRef, BytesStart, Event};

use crate::WorkbookError;

/// A byte range inside a part. Parts are bounded far below 4 GiB, so `u32` is enough and
/// keeps per-cell positions small.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) start: u32,
    pub(crate) end: u32,
}

impl Span {
    pub(crate) fn new(start: u64, end: u64) -> Self {
        Self {
            start: u32::try_from(start).unwrap_or(u32::MAX),
            end: u32::try_from(end).unwrap_or(u32::MAX),
        }
    }

    pub(crate) const fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    /// The text of this span in `xml` (empty when out of range).
    pub(crate) fn text(self, xml: &str) -> &str {
        xml.get(self.range()).unwrap_or_default()
    }
}

/// The part of a qualified name after its prefix (`x:row` → `row`).
pub(crate) fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

/// The prefix of a qualified name with its colon (`x:row` → `x:`), or `""`.
pub(crate) fn prefix(name: &str) -> &str {
    name.find(':')
        .and_then(|colon| name.get(..=colon))
        .unwrap_or_default()
}

/// The local name of a start tag.
pub(crate) fn tag_name<'a>(start: &'a BytesStart<'_>) -> &'a str {
    local(start.name().0)
}

/// The unescaped value of the attribute named `name` (prefix ignored), if present.
pub(crate) fn attr(start: &BytesStart<'_>, name: &str) -> Option<String> {
    start.attributes().flatten().find_map(|attribute| {
        (local(attribute.key.0) == name).then(|| {
            attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_or_else(|_| attribute.value.to_string(), Cow::into_owned)
        })
    })
}

/// Whether `start` has an attribute named `name` with a true value (`1` or `true`).
pub(crate) fn flag(start: &BytesStart<'_>, name: &str) -> bool {
    attr(start, name).is_some_and(|value| value == "1" || value == "true")
}

/// Escapes text for element content and attribute values.
pub(crate) fn escape(text: &str) -> Cow<'_, str> {
    quick_xml::escape::escape(text)
}

/// Decodes Excel's `_xHHHH_` escapes in cell text (`_x005F_` stands for a literal `_`).
pub(crate) fn decode_xstring(text: &str) -> Cow<'_, str> {
    if !text.contains("_x") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        let (before, tail) = rest.split_at(at);
        out.push_str(before);
        if let Some(ch) = xstring_escape(tail) {
            out.push(ch);
            rest = tail.get(7..).unwrap_or("");
        } else {
            out.push_str("_x");
            rest = tail.get(2..).unwrap_or("");
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The character an escape at the start of `text` (`_xHHHH_`) stands for.
fn xstring_escape(text: &str) -> Option<char> {
    let hex = text.strip_prefix("_x")?.get(..5)?.strip_suffix('_')?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    char::from_u32(u32::from_str_radix(hex, 16).ok()?)
}

/// Writes `text` for a cell's `<t>`: control characters (which XML cannot hold) as `_xHHHH_`
/// escapes, and a literal `_xHHHH_` with its underscore escaped, so Excel reads the text as
/// typed. The result still needs [`escape`].
pub(crate) fn encode_xstring(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, ch) in text.char_indices() {
        let literal_escape = ch == '_' && text.get(at..).and_then(xstring_escape).is_some();
        if literal_escape {
            out.push_str("_x005F_");
        } else if ch.is_control() && !matches!(ch, '\t' | '\n' | '\r') {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("_x{:04X}_", u32::from(ch)));
        } else {
            out.push(ch);
        }
    }
    out
}

/// Appends the text an entity or character reference stands for.
pub(crate) fn push_ref(reference: &BytesRef<'_>, out: &mut String) {
    if let Ok(Some(ch)) = reference.resolve_char_ref() {
        out.push(ch);
        return;
    }
    let name: &str = reference;
    match name {
        "amp" => out.push('&'),
        "lt" => out.push('<'),
        "gt" => out.push('>'),
        "quot" => out.push('"'),
        "apos" => out.push('\''),
        other => {
            out.push('&');
            out.push_str(other);
            out.push(';');
        }
    }
}

/// A reader over a whole part that keeps whitespace, so tag positions are exact.
pub(crate) fn reader(xml: &str) -> Reader<&[u8]> {
    let mut reader = Reader::from_str(xml);
    let config = reader.config_mut();
    config.trim_text(false);
    config.check_end_names = true;
    config.expand_empty_elements = false;
    reader
}

/// Reads the next event with the byte span it covered.
pub(crate) fn next<'a>(
    reader: &mut Reader<&'a [u8]>,
    part: &str,
) -> Result<(Event<'a>, Span), WorkbookError> {
    let before = reader.buffer_position();
    let event = reader
        .read_event()
        .map_err(|error| WorkbookError::Invalid(format!("{part}: {error}")))?;
    Ok((event, Span::new(before, reader.buffer_position())))
}

/// One attribute of a raw start tag: its name and its full `name="value"` text.
struct RawAttr<'a> {
    name: &'a str,
    text: &'a str,
}

/// Splits a raw start tag (`<name a="1" b='2'>` or `.../>`) into its name, attributes, and
/// whether it closes itself. `None` when it is not a well-formed start tag.
fn split_tag(tag: &str) -> Option<(&str, Vec<RawAttr<'_>>, bool)> {
    let body = tag.strip_prefix('<')?;
    let (body, empty) = match body.strip_suffix("/>") {
        Some(body) => (body, true),
        None => (body.strip_suffix('>')?, false),
    };
    let name_end = body
        .find(|ch: char| ch.is_ascii_whitespace())
        .unwrap_or(body.len());
    let name = body.get(..name_end)?;
    let mut rest = body.get(name_end..)?;
    let mut attrs = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let eq = rest.find('=')?;
        let attr_name = rest.get(..eq)?.trim_end();
        let after = rest.get(eq + 1..)?.trim_start();
        let quote = after
            .chars()
            .next()
            .filter(|ch| *ch == '"' || *ch == '\'')?;
        let close = after.get(1..)?.find(quote)? + 1;
        let consumed = rest.len() - after.len() + close + 1;
        attrs.push(RawAttr {
            name: attr_name,
            text: rest.get(..consumed)?,
        });
        rest = rest.get(consumed..)?;
    }
    Some((name, attrs, empty))
}

/// `tag` with attribute `name` set to `value` (escaped), or removed with `None`. Other
/// attributes keep their text and order; a new attribute goes last. `None` when `tag` is not a
/// well-formed start tag.
pub(crate) fn set_attr(tag: &str, name: &str, value: Option<&str>) -> Option<String> {
    let (tag_name, attrs, empty) = split_tag(tag)?;
    let mut out = String::with_capacity(tag.len() + 16);
    out.push('<');
    out.push_str(tag_name);
    let mut found = false;
    for attribute in &attrs {
        if local(attribute.name) == name && !attribute.name.starts_with("xmlns") {
            found = true;
            if let Some(value) = value {
                push_attr(&mut out, attribute.name, value);
            }
        } else {
            out.push(' ');
            out.push_str(attribute.text);
        }
    }
    if !found && let Some(value) = value {
        push_attr(&mut out, name, value);
    }
    out.push_str(if empty { "/>" } else { ">" });
    Some(out)
}

fn push_attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    out.push_str(&escape(value));
    out.push('"');
}

/// `tag` as an opening tag (a self-closing `<x/>` becomes `<x>`).
pub(crate) fn opening(tag: &str) -> String {
    tag.strip_suffix("/>")
        .map_or_else(|| tag.to_owned(), |body| format!("{}>", body.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_attr_replaces_adds_and_removes() {
        let tag = r#"<c r="A1" s='2' t="s">"#;
        assert_eq!(
            set_attr(tag, "r", Some("B3")).as_deref(),
            Some(r#"<c r="B3" s='2' t="s">"#)
        );
        assert_eq!(
            set_attr(tag, "t", None).as_deref(),
            Some(r#"<c r="A1" s='2'>"#)
        );
        assert_eq!(
            set_attr(r#"<row r="1" spans="1:3"/>"#, "ht", Some("a&b")).as_deref(),
            Some(r#"<row r="1" spans="1:3" ht="a&amp;b"/>"#)
        );
        assert_eq!(set_attr("<c", "r", None), None);
        assert_eq!(opening(r"<sheetData />"), "<sheetData>");
    }

    #[test]
    fn names_split_into_prefix_and_local_part() {
        assert_eq!(local("x:row"), "row");
        assert_eq!(prefix("x:row"), "x:");
        assert_eq!(prefix("row"), "");
    }

    #[test]
    fn excel_escapes_round_trip() {
        assert_eq!(decode_xstring("a_x000D_b_x005F_x0041_"), "a\rb_x0041_");
        assert_eq!(
            decode_xstring("_x12_ _xZZZZ_ _xD800_"),
            "_x12_ _xZZZZ_ _xD800_"
        );
        let typed = "id_x0041_\u{1}_";
        assert_eq!(encode_xstring(typed), "id_x005F_x0041__x0001__");
        assert_eq!(decode_xstring(&encode_xstring(typed)), typed);
    }
}
