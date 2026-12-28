//! CresoEdit patch: copied files on the clipboard, in the formats of file managers.
//!
//! A file manager offers copied files as `text/uri-list` (Qt, GTK 4) or as
//! `x-special/gnome-copied-files` (GTK 3), and often as plain text too. Upstream reads and
//! writes the text and images only; under Wayland a Qt file manager offers no text at all, so
//! nothing was read. The files are returned as [`ClipboardEntry::ExternalPaths`], after the text
//! or image entry. A clipboard item written with `ExternalPaths` is offered in both formats next
//! to its text ([`offered_mime_types`], [`encode`]), so the files can be pasted in a file manager.

use std::path::PathBuf;

use gpui::{ClipboardEntry, ClipboardItem, ExternalPaths};

/// Mime types that carry copied files, in the order they are preferred.
pub(crate) const MIME_TYPES: [&str; 2] = ["text/uri-list", "x-special/gnome-copied-files"];

/// The mime types [`encode`] offers for `item`: [`MIME_TYPES`] when it holds files, else none.
pub(crate) fn offered_mime_types(item: &ClipboardItem) -> &'static [&'static str] {
    if file_uris(item).next().is_some() {
        &MIME_TYPES
    } else {
        &[]
    }
}

/// The files of `item` in the format of `mime_type`, if it is one of [`MIME_TYPES`] and `item`
/// holds files: a `text/uri-list` (RFC 2483, CRLF line ends) or the GNOME format, which starts
/// with the `copy` verb. Paths are percent-encoded `file://` URIs.
pub(crate) fn encode(item: &ClipboardItem, mime_type: &str) -> Option<Vec<u8>> {
    let uris: Vec<String> = file_uris(item).collect();
    if uris.is_empty() {
        return None;
    }
    let content = match mime_type {
        "text/uri-list" => uris.iter().map(|uri| format!("{uri}\r\n")).collect(),
        "x-special/gnome-copied-files" => format!("copy\n{}", uris.join("\n")),
        _ => return None,
    };
    Some(content.into_bytes())
}

/// The `file://` URIs of the absolute paths in the `ExternalPaths` entries of `item`.
fn file_uris(item: &ClipboardItem) -> impl Iterator<Item = String> + '_ {
    item.entries()
        .iter()
        .flat_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) => paths.paths(),
            _ => &[],
        })
        .filter_map(|path| url::Url::from_file_path(path).ok())
        .map(String::from)
}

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

    fn copied(paths: &[&str]) -> ClipboardItem {
        ClipboardItem {
            entries: vec![
                ClipboardEntry::String(gpui::ClipboardString::new(paths.join("\n"))),
                ClipboardEntry::ExternalPaths(ExternalPaths(
                    paths.iter().map(PathBuf::from).collect(),
                )),
            ],
        }
    }

    #[test]
    fn copied_files_are_offered_as_percent_encoded_uris() {
        let item = copied(&["/home/u/a b.txt", "/home/u/\u{e4} #1%?.md", "/home/u/dir"]);
        assert_eq!(offered_mime_types(&item), MIME_TYPES);
        let uris = "file:///home/u/a%20b.txt\r\nfile:///home/u/%C3%A4%20%231%25%3F.md\r\n\
                    file:///home/u/dir\r\n";
        assert_eq!(
            encode(&item, "text/uri-list").as_deref(),
            Some(uris.as_bytes())
        );
        let gnome = "copy\nfile:///home/u/a%20b.txt\nfile:///home/u/%C3%A4%20%231%25%3F.md\n\
                     file:///home/u/dir";
        assert_eq!(
            encode(&item, "x-special/gnome-copied-files").as_deref(),
            Some(gnome.as_bytes())
        );
        assert_eq!(encode(&item, "text/plain;charset=utf-8"), None);
    }

    #[test]
    fn copied_files_read_back_as_the_same_paths() {
        let item = copied(&["/home/u/a b.txt", "/home/u/\u{e4} #1%?.md"]);
        for mime_type in MIME_TYPES {
            let bytes = encode(&item, mime_type).expect("encoded files");
            assert_eq!(
                parse(&bytes).map(|files| files.paths().to_vec()),
                Some(vec![
                    PathBuf::from("/home/u/a b.txt"),
                    PathBuf::from("/home/u/\u{e4} #1%?.md"),
                ])
            );
        }
    }

    #[test]
    fn text_and_relative_paths_offer_no_files() {
        for item in [
            ClipboardItem::new_string("/home/u/a.txt".into()),
            copied(&["a.txt"]),
        ] {
            assert!(offered_mime_types(&item).is_empty());
            for mime_type in MIME_TYPES {
                assert_eq!(encode(&item, mime_type), None);
            }
        }
    }
}
