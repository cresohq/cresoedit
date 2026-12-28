//! `file://` URIs for definition links: the editor component carries a jump target as a URI, and
//! the workspace turns it back into the path it opens.

use std::path::{Path, PathBuf};
use std::str::FromStr as _;

use creso_core::percent_decode_bytes;
use lsp_types::Uri;

/// Encodes an absolute filesystem path into a valid `file://` [`Uri`].
pub(crate) fn path_to_file_uri(path: &Path) -> Option<Uri> {
    let raw = path.to_str()?;
    let mut encoded = String::with_capacity(raw.len() + 16);
    encoded.push_str("file://");
    if !raw.starts_with('/') {
        encoded.push('/');
    }
    for byte in raw.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~');
        if keep {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut encoded, "%{byte:02X}");
        }
    }
    Uri::from_str(&encoded).ok()
}

/// Decodes a `file://` URI string back into a local [`PathBuf`].
pub(crate) fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = String::from_utf8(percent_decode_bytes(rest)).ok()?;
    #[cfg(windows)]
    let decoded = windows_path(&decoded).to_owned();
    Some(PathBuf::from(decoded))
}

/// The Windows path in a decoded URI path: [`path_to_file_uri`] puts the URI's `/` in front of
/// a drive (`/C:\…`) or a UNC or verbatim prefix (`/\\?\C:\…`), which Windows cannot open.
#[cfg(any(windows, test))]
fn windows_path(decoded: &str) -> &str {
    let bytes = decoded.as_bytes();
    let drive = matches!(bytes, [b'/', b'a'..=b'z' | b'A'..=b'Z', b':', ..]);
    if drive || bytes.starts_with(br"/\\") {
        decoded.get(1..).unwrap_or(decoded)
    } else {
        decoded
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::path::PathBuf;

    use super::{file_uri_to_path, path_to_file_uri, windows_path};

    #[test]
    fn file_uri_roundtrips_spaces_and_unicode() -> Result<(), Box<dyn Error>> {
        #[cfg(windows)]
        let paths = [
            r"C:\Users\dev\My Project\Überblick\OrderService.php",
            r"\\?\C:\Users\dev\My Project\OrderService.php",
            r"\\server\share\OrderService.php",
        ];
        #[cfg(not(windows))]
        let paths = [
            "/Users/dev/My Project/Überblick/OrderService.php",
            // Characters with a meaning in URIs.
            "/srv/100%25 done/#1?.rs",
        ];
        for path in paths.map(PathBuf::from) {
            let uri = path_to_file_uri(&path).ok_or("failed to encode URI")?;
            let decoded = file_uri_to_path(uri.as_str()).ok_or("failed to decode URI")?;
            assert_eq!(decoded, path);
        }
        Ok(())
    }

    #[test]
    fn other_uris_and_broken_escapes_open_no_file() {
        assert_eq!(file_uri_to_path("https://example.com/a.rs"), None);
        // Not UTF-8: opening a similar name instead would be the wrong file.
        assert_eq!(file_uri_to_path("file:///srv/%FF.rs"), None);
    }

    #[test]
    fn windows_paths_lose_only_the_uri_slash() {
        assert_eq!(windows_path(r"/C:\a\b.rs"), r"C:\a\b.rs");
        assert_eq!(windows_path(r"/\\?\C:\a"), r"\\?\C:\a");
        assert_eq!(windows_path(r"/\\server\share"), r"\\server\share");
        assert_eq!(windows_path("/home/dev/a.rs"), "/home/dev/a.rs");
        assert_eq!(windows_path("/1:/x"), "/1:/x");
    }
}
