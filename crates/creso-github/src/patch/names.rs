//! File names in `diff --git` headers, including C-style quoted ones.

/// Reads the new path from the rest of `diff --git a/<old> b/<new>`.
///
/// Either name may be quoted. Unquoted names that contain ` b/` are split in
/// the middle when both names are equal (a modified file); otherwise the first
/// ` b/` wins, and later `+++`/`rename to` lines correct the name.
pub(super) fn header_new_path(rest: &str) -> Option<String> {
    let rest = strip_line_end(rest);
    if rest.starts_with('"') {
        let (_, after) = unquote(rest)?;
        return token_path(after.strip_prefix(' ')?, "b/");
    }
    if let Some(start) = rest.find(" \"b/")
        && let Some(path) = rest.get(start + 1..).and_then(|b| token_path(b, "b/"))
    {
        return Some(path);
    }
    let name = rest.strip_prefix("a/")?;
    if let Some(path) = equal_halves(name) {
        return Some(path.to_owned());
    }
    let (_, new) = name.split_once(" b/")?;
    Some(new.to_owned())
}

/// Reads the name from the rest of a `+++`, `---`, or `rename to` line.
///
/// Returns `None` for `/dev/null` and for names without `prefix`.
pub(super) fn line_path(rest: &str, prefix: &str) -> Option<String> {
    let rest = strip_line_end(rest);
    // Git ends unquoted names that contain a space with a tab.
    let rest = rest.strip_suffix('\t').unwrap_or(rest);
    if rest == "/dev/null" {
        return None;
    }
    token_path(rest, prefix)
}

/// Unquotes `token` when it starts with `"` and strips `prefix`.
///
/// A quoted token must make up the whole input.
fn token_path(token: &str, prefix: &str) -> Option<String> {
    if token.starts_with('"') {
        let (name, after) = unquote(token)?;
        if !after.is_empty() {
            return None;
        }
        return name.strip_prefix(prefix).map(str::to_owned);
    }
    token.strip_prefix(prefix).map(str::to_owned)
}

/// `<name> b/<name>` → `<name>`.
fn equal_halves(name: &str) -> Option<&str> {
    let half = name.len().checked_sub(3)? / 2;
    let old = name.get(..half)?;
    let new = name.get(half..)?.strip_prefix(" b/")?;
    (old == new).then_some(new)
}

fn strip_line_end(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// Unquotes a C-style quoted name at the start of `token`.
///
/// Returns the name (octal escapes decoded as UTF-8 bytes) and the text after
/// the closing quote, or `None` when `token` is not a complete quoted name.
pub(super) fn unquote(token: &str) -> Option<(String, &str)> {
    let body = token.strip_prefix('"')?;
    let bytes = body.as_bytes();
    let mut name = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        i += 1;
        match byte {
            b'"' => {
                let after = body.get(i..)?;
                return Some((String::from_utf8_lossy(&name).into_owned(), after));
            }
            b'\\' => {
                let escape = *bytes.get(i)?;
                i += 1;
                if (b'0'..=b'3').contains(&escape) {
                    let digits = bytes.get(i..i + 2)?;
                    i += 2;
                    name.push(octal(escape, digits)?);
                } else {
                    name.push(simple_escape(escape)?);
                }
            }
            other => name.push(other),
        }
    }
    None
}

/// Decodes `\ddd` from its first digit and the two following ones.
fn octal(first: u8, rest: &[u8]) -> Option<u8> {
    rest.iter().try_fold(first - b'0', |value, &digit| {
        if (b'0'..=b'7').contains(&digit) {
            Some(value * 8 + (digit - b'0'))
        } else {
            None
        }
    })
}

const fn simple_escape(escape: u8) -> Option<u8> {
    Some(match escape {
        b'"' => b'"',
        b'\\' => b'\\',
        b'a' => 0x07,
        b'b' => 0x08,
        b'f' => 0x0c,
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'v' => 0x0b,
        _ => return None,
    })
}
