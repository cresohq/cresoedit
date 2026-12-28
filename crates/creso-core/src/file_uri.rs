//! Local `file://` URIs, as file managers and desktop launchers write them.

use std::path::PathBuf;

/// The path of a `file://` URI on this machine. The host must be empty or `localhost`.
///
/// Percent escapes are decoded. A `%` that starts no escape is kept, because Qt writes the text
/// form of copied files unescaped. `None` for other schemes, remote hosts, a path that is not
/// UTF-8 after decoding, and the root directory alone.
#[must_use]
pub fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = if rest.starts_with('/') {
        rest
    } else {
        let (host, path) = rest.split_at(rest.find('/')?);
        if !host.eq_ignore_ascii_case("localhost") {
            return None;
        }
        path
    };
    let decoded = percent_decode(path)?;
    #[cfg(windows)]
    if let [b'/', b'a'..=b'z' | b'A'..=b'Z', b':', b'/', ..] = decoded.as_bytes() {
        return decoded.strip_prefix('/').map(PathBuf::from);
    }
    (decoded.len() > 1).then(|| PathBuf::from(decoded))
}

/// Decodes `%XX` escapes. `None` when the result is not UTF-8 or contains a NUL byte.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = percent_decode_bytes(text);
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Decodes `%XX` escapes. A `%` that starts no escape is kept.
#[must_use]
pub fn percent_decode_bytes(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        let mut lookahead = rest.clone();
        let escaped = lookahead
            .next()
            .zip(lookahead.next())
            .filter(|_| byte == b'%')
            .and_then(|(high, low)| Some((hex_value(high)? << 4) | hex_value(low)?));
        if let Some(escaped) = escaped {
            bytes.push(escaped);
            rest = lookahead;
        } else {
            bytes.push(byte);
        }
    }
    bytes
}

const fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_local_file_uris() {
        for (uri, path) in [
            ("file:///home/u/a%20b.txt", "/home/u/a b.txt"),
            ("file:///home/u/%C3%A4.md", "/home/u/ä.md"),
            ("file:///home/u/a b.txt", "/home/u/a b.txt"),
            ("file://localhost/tmp/x", "/tmp/x"),
            ("file://LOCALHOST/tmp/x", "/tmp/x"),
            ("file:///tmp/100%.txt", "/tmp/100%.txt"),
            ("file:///tmp/50%zz", "/tmp/50%zz"),
            ("file:///tmp/%41%2f%2F", "/tmp/A//"),
        ] {
            assert_eq!(file_uri_path(uri), Some(PathBuf::from(path)), "{uri}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn drive_urls_open_as_absolute_paths() {
        assert_eq!(
            file_uri_path("file:///C:/My%20project/%C3%A4.md"),
            Some(PathBuf::from("C:/My project/ä.md"))
        );
    }

    #[test]
    fn rejects_everything_else() {
        for uri in [
            "",
            "/home/u/a.txt",
            "https://example.com/a.txt",
            "file://example.com/tmp/a.txt",
            "file:relative.txt",
            "file://",
            "file:///",
            "file://localhost",
            "file:///tmp/a%00b",
            "file:///tmp/%FF",
        ] {
            assert_eq!(file_uri_path(uri), None, "{uri}");
        }
    }

    #[test]
    fn decoded_bytes_may_be_any_bytes_and_stray_percent_signs_stay() {
        for (text, bytes) in [
            ("a%FF%00b", &b"a\xFF\0b"[..]),
            ("%%41", b"%A"),
            ("%4", b"%4"),
            ("%", b"%"),
            ("%4%41", b"%4A"),
            ("%\u{e4}1", "%\u{e4}1".as_bytes()),
        ] {
            assert_eq!(percent_decode_bytes(text), bytes, "{text}");
        }
    }
}
