//! CresoEdit patch: files copied in a file manager, read from the clipboard.
//!
//! A file manager offers copied files as `text/uri-list` (Qt, GTK 4) or as
//! `x-special/gnome-copied-files` (GTK 3), and often as plain text too. Upstream reads the text
//! and images only; under Wayland a Qt file manager offers no text at all, so nothing was read.
//! The files are returned as [`ClipboardEntry::ExternalPaths`], after the text or image entry.

use std::path::PathBuf;

use gpui::{ClipboardEntry, ClipboardItem, ExternalPaths};

/// Mime types that carry copied files, in the order they are preferred.
pub(crate) const MIME_TYPES: [&str; 2] = ["text/uri-list", "x-special/gnome-copied-files"];

/// The local files in the content of one of [`MIME_TYPES`]: one `file://` URI per line. Empty
/// lines, `#` comments and the `copy` / `cut` line of the GNOME format are skipped, and so are
/// URIs that are not local files.
pub(crate) fn parse(bytes: &[u8]) -> Option<ExternalPaths> {
    let text = std::str::from_utf8(bytes).ok()?;
    let paths: Vec<PathBuf> = text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("file:"))
        .filter_map(|line| url::Url::parse(line).ok()?.to_file_path().ok())
        .collect();
    (!paths.is_empty()).then(|| ExternalPaths(paths.into()))
}

/// `item` with `files` added as its last entry.
pub(crate) fn with_files(
    item: Option<ClipboardItem>,
    files: Option<ExternalPaths>,
) -> Option<ClipboardItem> {
    let Some(files) = files else {
        return item;
    };
    let mut item = item.unwrap_or_else(|| ClipboardItem {
        entries: Vec::new(),
    });
    item.entries.push(ClipboardEntry::ExternalPaths(files));
    Some(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(item: &ClipboardItem) -> Vec<PathBuf> {
        item.entries()
            .iter()
            .flat_map(|entry| match entry {
                ClipboardEntry::ExternalPaths(paths) => paths.paths().to_vec(),
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn reads_uri_lists_and_the_gnome_format() {
        let uri_list = b"# copied\r\nfile:///home/u/a%20b.txt\r\nfile:///home/u/%C3%A4.md\r\n";
        let expected = vec![
            PathBuf::from("/home/u/a b.txt"),
            PathBuf::from("/home/u/\u{e4}.md"),
        ];
        assert_eq!(
            parse(uri_list).map(|files| files.paths().to_vec()),
            Some(expected.clone())
        );
        let gnome = b"copy\nfile:///home/u/a%20b.txt\nfile:///home/u/%C3%A4.md";
        assert_eq!(
            parse(gnome).map(|files| files.paths().to_vec()),
            Some(expected)
        );
    }

    #[test]
    fn content_without_local_files_is_no_file_list() {
        for content in [
            &b""[..],
            b"copy\n",
            b"hello",
            b"/home/u/a.txt",
            b"https://example.com/a.txt\r\n",
            b"file://example.com/share/a.txt\r\n",
            b"\xff\xfe",
        ] {
            assert!(parse(content).is_none(), "{content:?}");
        }
    }

    #[test]
    fn files_come_after_the_text() {
        let files = parse(b"file:///tmp/a.txt\n");
        let item = with_files(Some(ClipboardItem::new_string("a.txt".into())), files);
        let item = item.expect("an item with text and files");
        assert_eq!(item.text().as_deref(), Some("a.txt"));
        assert_eq!(paths(&item), [PathBuf::from("/tmp/a.txt")]);

        let only_files = with_files(None, parse(b"file:///tmp/a.txt\n")).expect("an item");
        assert_eq!(only_files.entries().len(), 1);
        assert_eq!(paths(&only_files), [PathBuf::from("/tmp/a.txt")]);

        assert!(with_files(None, None).is_none());
    }
}
