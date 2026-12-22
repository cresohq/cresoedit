//! LSP counts lines and UTF-16 units and names files by URI; CresoEdit uses UTF-8 byte offsets
//! and paths.

use std::fmt::Write as _;
use std::ops::Range;

use serde_json::{Value, json};

/// The LSP position of byte `offset`.
pub(super) fn at(text: &str, offset: usize) -> Value {
    let before = text.get(..offset).unwrap_or(text);
    let start = before.rfind('\n').map_or(0, |index| index + 1);
    let units = before
        .get(start..)
        .map_or(0, |line| line.encode_utf16().count());
    json!({"line": before.matches('\n').count(), "character": units})
}

/// The byte offset of an LSP position. A position after the end of its line means that end.
fn offset(text: &str, position: &Value) -> Option<usize> {
    let number = |name: &str| usize::try_from(position.get(name)?.as_u64()?).ok();
    let mut start = 0;
    for _ in 0..number("line")? {
        start += text.get(start..)?.find('\n')? + 1;
    }
    let line = text.get(start..)?.split(['\r', '\n']).next()?;
    let mut units = number("character")?;
    for (index, character) in line.char_indices() {
        if units < character.len_utf16() {
            return Some(start + index);
        }
        units -= character.len_utf16();
    }
    Some(start + line.len())
}

/// The byte range of an LSP range.
pub(super) fn range(text: &str, range: &Value) -> Option<Range<usize>> {
    let start = offset(text, range.get("start")?)?;
    let end = offset(text, range.get("end")?)?;
    Some(start..end.max(start))
}

pub(super) fn uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

pub(super) fn path(uri: &str) -> Option<String> {
    let mut rest = uri.strip_prefix("file://")?.bytes();
    let mut path = Vec::new();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let digits = [rest.next()?, rest.next()?];
            path.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
        } else {
            path.push(byte);
        }
    }
    String::from_utf8(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_utf16_units() {
        let text = "a\nü𝄞b\r\nc";
        for (offset_, line, character) in [(0, 0, 0), (2, 1, 0), (4, 1, 1), (8, 1, 3), (11, 2, 0)] {
            let position = json!({"line": line, "character": character});
            assert_eq!(at(text, offset_), position);
            assert_eq!(offset(text, &position), Some(offset_));
        }
        // Behind the end of a line, and behind the last line.
        assert_eq!(offset(text, &json!({"line": 1, "character": 99})), Some(9));
        assert_eq!(offset(text, &json!({"line": 9, "character": 0})), None);
    }

    #[test]
    fn paths_survive_uris() {
        let name = "/tmp/Größe 1/a+b.c";
        assert_eq!(uri(name), "file:///tmp/Gr%C3%B6%C3%9Fe%201/a%2Bb.c");
        assert_eq!(path(&uri(name)).as_deref(), Some(name));
        assert_eq!(path("http://example.com"), None);
        assert_eq!(path("file:///a%"), None);
    }
}
