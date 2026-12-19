//! Edits one top-level member of a JSONC object file (a user snippet file) in place, so the
//! user's comments, order, and formatting around it stay as they were.

use creso_core::snippets::jsonc_to_json;
use serde_json::{Map, Value};

/// A top-level `"key": value` member and its byte range in the text.
struct Member {
    key: String,
    start: usize,
    end: usize,
}

/// Where the members of the top-level object are.
struct Layout {
    members: Vec<Member>,
    /// Index of the closing `}`.
    close: usize,
    /// End of the last value (or of the `{` when there is none).
    last_value_end: usize,
    /// Whether a comma follows the last value.
    trailing_comma: bool,
}

/// The text after setting member `key` to `value` (`None` removes it). Fails when the text is
/// not a JSONC object or the member to remove does not exist.
pub(crate) fn set_member(text: &str, key: &str, value: Option<&Value>) -> Result<String, String> {
    let layout = scan(text.as_bytes())?;
    let existing = layout.members.iter().rposition(|member| member.key == key);
    let edited = match (value, existing.and_then(|index| layout.members.get(index))) {
        (Some(value), Some(member)) => splice(text, member.start, member.end, &entry(key, value)?),
        (Some(value), None) => append(text, &layout, &entry(key, value)?),
        (None, Some(member)) => remove(text, &layout, member),
        (None, None) => return Err(format!("There is no member `{key}`.")),
    };
    check(text, &edited, key, value)?;
    Ok(edited)
}

/// `"key": value` with the value indented for a top-level member.
fn entry(key: &str, value: &Value) -> Result<String, String> {
    let key = serde_json::to_string(key).map_err(|err| err.to_string())?;
    let value = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    Ok(format!("{key}: {}", value.replace('\n', "\n  ")))
}

fn splice(text: &str, start: usize, end: usize, with: &str) -> String {
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(text.get(..start).unwrap_or_default());
    out.push_str(with);
    out.push_str(text.get(end..).unwrap_or_default());
    out
}

fn append(text: &str, layout: &Layout, entry: &str) -> String {
    let comma = if layout.members.is_empty() || layout.trailing_comma {
        ""
    } else {
        ","
    };
    let head = text.get(..layout.last_value_end).unwrap_or_default();
    let between = text
        .get(layout.last_value_end..layout.close)
        .unwrap_or_default()
        .trim_end();
    let tail = text.get(layout.close..).unwrap_or_default();
    format!("{head}{comma}{between}\n  {entry}\n{tail}")
}

fn remove(text: &str, layout: &Layout, member: &Member) -> String {
    let bytes = text.as_bytes();
    let after = skip_trivia(bytes, member.end);
    if bytes.get(after) == Some(&b',') {
        // Drop the member, its comma, and the rest of its line when only blanks are left.
        let mut end = after + 1;
        while matches!(bytes.get(end), Some(b' ' | b'\t')) {
            end += 1;
        }
        if bytes.get(end) == Some(&b'\n') {
            end += 1;
        }
        let mut start = member.start;
        while start > 0 && matches!(bytes.get(start - 1), Some(b' ' | b'\t')) {
            start -= 1;
        }
        return splice(text, start, end, "");
    }
    // The last member: drop the comma after the one before it.
    let previous_end = layout
        .members
        .iter()
        .filter(|other| other.end <= member.start)
        .map(|other| other.end)
        .max();
    previous_end.map_or_else(
        || splice(text, member.start, member.end, ""),
        |previous_end| splice(text, previous_end, member.end, ""),
    )
}

/// The edit must leave a valid object with the other members unchanged.
fn check(before: &str, after: &str, key: &str, value: Option<&Value>) -> Result<(), String> {
    let parse = |text: &str| match serde_json::from_str(&jsonc_to_json(text)) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    };
    let (Some(mut old), Some(mut new)) = (parse(before), parse(after)) else {
        return Err(String::from("The file could not be edited safely."));
    };
    let changed = new.remove(key);
    old.remove(key);
    if old != new || changed.as_ref() != value {
        return Err(String::from("The file could not be edited safely."));
    }
    Ok(())
}

fn scan(bytes: &[u8]) -> Result<Layout, String> {
    let invalid = || String::from("The file is not a JSON object.");
    let open = skip_trivia(bytes, 0);
    if bytes.get(open) != Some(&b'{') {
        return Err(invalid());
    }
    let mut layout = Layout {
        members: Vec::new(),
        close: 0,
        last_value_end: open + 1,
        trailing_comma: false,
    };
    let mut at = skip_trivia(bytes, open + 1);
    loop {
        match bytes.get(at) {
            Some(b'}') => {
                layout.close = at;
                return Ok(layout);
            }
            Some(b'"') => {
                let key_end = skip_string(bytes, at).ok_or_else(invalid)?;
                let raw = bytes.get(at..key_end).ok_or_else(invalid)?;
                let key: String = serde_json::from_slice(raw).map_err(|_| invalid())?;
                let colon = skip_trivia(bytes, key_end);
                if bytes.get(colon) != Some(&b':') {
                    return Err(invalid());
                }
                let value_start = skip_trivia(bytes, colon + 1);
                let value_end = skip_value(bytes, value_start).ok_or_else(invalid)?;
                layout.members.push(Member {
                    key,
                    start: at,
                    end: value_end,
                });
                layout.last_value_end = value_end;
                layout.trailing_comma = false;
                at = skip_trivia(bytes, value_end);
                if bytes.get(at) == Some(&b',') {
                    layout.trailing_comma = true;
                    at = skip_trivia(bytes, at + 1);
                }
            }
            _ => return Err(invalid()),
        }
    }
}

/// The index after whitespace and comments from `at`.
fn skip_trivia(bytes: &[u8], mut at: usize) -> usize {
    loop {
        match (bytes.get(at), bytes.get(at + 1)) {
            (Some(b' ' | b'\t' | b'\n' | b'\r'), _) => at += 1,
            (Some(b'/'), Some(b'/')) => {
                while !matches!(bytes.get(at), None | Some(b'\n')) {
                    at += 1;
                }
            }
            (Some(b'/'), Some(b'*')) => {
                at += 2;
                while bytes.get(at).is_some()
                    && !(bytes.get(at) == Some(&b'*') && bytes.get(at + 1) == Some(&b'/'))
                {
                    at += 1;
                }
                at = (at + 2).min(bytes.len());
            }
            _ => return at,
        }
    }
}

/// The index after the string starting at `at`.
fn skip_string(bytes: &[u8], at: usize) -> Option<usize> {
    let mut index = at + 1;
    loop {
        match bytes.get(index)? {
            b'\\' => index += 2,
            b'"' => return Some(index + 1),
            _ => index += 1,
        }
    }
}

/// The index after the value starting at `at`.
fn skip_value(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes.get(at)? {
        b'"' => skip_string(bytes, at),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut index = at;
            loop {
                index = skip_trivia(bytes, index);
                match bytes.get(index)? {
                    b'"' => index = skip_string(bytes, index)?,
                    b'{' | b'[' => {
                        depth += 1;
                        index += 1;
                    }
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        index += 1;
                        if depth == 0 {
                            return Some(index);
                        }
                    }
                    _ => index += 1,
                }
            }
        }
        _ => {
            let mut index = at;
            while !matches!(
                bytes.get(index),
                None | Some(b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r' | b'/')
            ) {
                index += 1;
            }
            (index > at).then_some(index)
        }
    }
}

/// An object with one member, for a file that does not exist yet.
pub(crate) fn new_object(key: &str, value: &Value) -> Result<String, String> {
    let mut map = Map::new();
    map.insert(key.to_owned(), value.clone());
    let mut text =
        serde_json::to_string_pretty(&Value::Object(map)).map_err(|err| err.to_string())?;
    text.push('\n');
    Ok(text)
}
