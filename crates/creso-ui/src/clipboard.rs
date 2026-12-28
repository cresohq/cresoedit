//! Native clipboard representations used by the agent prompt and Explorer.

use std::path::PathBuf;

use creso_kit::{App, ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths};

pub(crate) fn clipboard_paths(item: &ClipboardItem) -> impl Iterator<Item = &PathBuf> {
    item.entries().iter().flat_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => paths.paths(),
        _ => &[],
    })
}

/// The text form of copied files: one path per line.
pub(crate) fn paths_as_text(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| creso_ssh::path::plain(path))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Copied files as a clipboard item: the paths as text for text fields, then the files for file
/// managers (the Linux backend offers them as `text/uri-list` and `x-special/gnome-copied-files`).
pub(crate) fn files_item(paths: &[PathBuf]) -> ClipboardItem {
    ClipboardItem {
        entries: vec![
            ClipboardEntry::String(ClipboardString::new(paths_as_text(paths))),
            // File managers on Windows do not take verbatim paths (`\\?\C:\…`).
            ClipboardEntry::ExternalPaths(ExternalPaths(
                paths
                    .iter()
                    .map(|path| PathBuf::from(creso_ssh::path::plain(path)))
                    .collect(),
            )),
        ],
    }
}

/// Whether `item` is what [`write_files`] wrote for `paths`, read back from the clipboard.
pub(crate) fn holds_copied_files(item: &ClipboardItem, paths: &[PathBuf]) -> bool {
    !paths.is_empty() && item.text().is_some_and(|text| text == paths_as_text(paths))
}

/// Puts `paths` on the clipboard as files that a file manager can paste, and as text.
pub(crate) fn write_files(cx: &App, paths: &[PathBuf]) {
    #[cfg(target_os = "macos")]
    {
        // GPUI writes only the text of an item with several entries on macOS.
        let pasteboard = objc2_app_kit::NSPasteboard::generalPasteboard();
        if macos::write_files(&pasteboard, paths) {
            return;
        }
        tracing::warn!("could not write the copied files to the pasteboard; writing text only");
    }
    cx.write_to_clipboard(files_item(paths));
}

pub(crate) fn read_clipboard(cx: &App) -> Option<ClipboardItem> {
    let item = cx.read_from_clipboard();
    #[cfg(target_os = "macos")]
    {
        if item
            .as_ref()
            .is_some_and(|item| clipboard_paths(item).next().is_some())
        {
            return item;
        }
        let pasteboard = objc2_app_kit::NSPasteboard::generalPasteboard();
        if let Some(paths) = macos::file_urls(&pasteboard) {
            return Some(paths);
        }
        if !item.as_ref().is_some_and(|item| {
            item.entries()
                .iter()
                .any(|entry| matches!(entry, ClipboardEntry::Image(_)))
        }) && let Some(image) = macos::image(&pasteboard)
        {
            return Some(image);
        }
    }
    item
}

#[cfg(target_os = "macos")]
mod macos {
    use std::path::PathBuf;

    use creso_kit::{ClipboardEntry, ClipboardItem, ExternalPaths, Image, ImageFormat};
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSString, NSURL};

    /// Writes one pasteboard item per path with its file URL, as Finder does, so Finder pastes
    /// the files. The first item also carries all paths as text, one per line, which is what
    /// text fields paste. `AppKit` derives the legacy file list GPUI reads from the file URLs.
    pub(super) fn write_files(pasteboard: &NSPasteboard, paths: &[PathBuf]) -> bool {
        let file_url_type = NSString::from_str("public.file-url");
        let text_type = NSString::from_str("public.utf8-plain-text");
        let items = paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let item = NSPasteboardItem::new();
                item.setString_forType(&NSString::from_str(&file_url(path)), &file_url_type);
                if index == 0 {
                    item.setString_forType(
                        &NSString::from_str(&super::paths_as_text(paths)),
                        &text_type,
                    );
                }
                ProtocolObject::<dyn NSPasteboardWriting>::from_retained(item)
            })
            .collect::<Vec<_>>();
        if items.is_empty() {
            return false;
        }
        pasteboard.clearContents();
        pasteboard.writeObjects(&NSArray::from_retained_slice(&items))
    }

    /// A `file://` URL for `path` with every byte outside the unreserved set and `/`
    /// percent-encoded. Built by hand because `NSURL` decomposes Unicode (NFD) and asks the file
    /// system whether the path is a folder; Finder pastes folders without a trailing slash.
    pub(super) fn file_url(path: &std::path::Path) -> String {
        use std::os::unix::ffi::OsStrExt as _;

        let mut url = String::from("file://");
        for &byte in path.as_os_str().as_bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
                url.push(char::from(byte));
            } else {
                url.push('%');
                for digit in [byte >> 4, byte & 0xF] {
                    url.extend(
                        char::from_digit(u32::from(digit), 16).map(|c| c.to_ascii_uppercase()),
                    );
                }
            }
        }
        url
    }

    pub(super) fn file_urls(pasteboard: &NSPasteboard) -> Option<ClipboardItem> {
        // GPUI reads the legacy file list. Finder can also put a file URL on each item.
        let file_url_type = NSString::from_str("public.file-url");
        let items = pasteboard.pasteboardItems()?;
        let paths = items
            .iter()
            .filter_map(|item| item.stringForType(&file_url_type))
            .filter_map(|value| file_url_path(&value))
            .collect::<Vec<_>>();
        if paths.is_empty() {
            return None;
        }
        Some(ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                paths.into_iter().collect(),
            ))],
        })
    }

    fn file_url_path(value: &NSString) -> Option<PathBuf> {
        let url = NSURL::URLWithString(value)?;
        if !url.isFileURL()
            || url.host().is_some_and(|host| {
                let host = host.to_string();
                !host.is_empty() && !host.eq_ignore_ascii_case("localhost")
            })
        {
            return None;
        }
        let path = PathBuf::from(url.path()?.to_string());
        path.is_absolute().then_some(path)
    }

    pub(super) fn image(pasteboard: &NSPasteboard) -> Option<ClipboardItem> {
        // GPUI prefers text when the pasteboard offers both text and an image.
        let types = pasteboard.types()?;
        [
            ("public.png", ImageFormat::Png),
            ("public.tiff", ImageFormat::Tiff),
        ]
        .into_iter()
        .find_map(|(name, format)| {
            let kind = NSString::from_str(name);
            if !types.containsObject(&kind) {
                return None;
            }
            let data = pasteboard.dataForType(&kind)?;
            Some(ClipboardItem {
                entries: vec![ClipboardEntry::Image(Image::from_bytes(
                    format,
                    data.to_vec(),
                ))],
            })
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn reads_only_local_file_urls_and_decodes_finder_escaping() {
            let url = NSString::from_str("file:///tmp/Screen%20Shot%20%C3%A4.png");
            assert_eq!(
                file_url_path(&url),
                Some(PathBuf::from("/tmp/Screen Shot ä.png"))
            );
            let url = NSString::from_str("file://localhost/tmp/test.txt");
            assert_eq!(file_url_path(&url), Some(PathBuf::from("/tmp/test.txt")));
            for url in [
                "https://example.com/test.txt",
                "file://example.com/tmp/test.txt",
                "file:relative.txt",
            ] {
                assert_eq!(file_url_path(&NSString::from_str(url)), None);
            }
        }

        #[test]
        fn copied_files_are_written_as_finder_file_urls_and_text() {
            let paths = [
                PathBuf::from("/tmp/a b/\u{e4} #1%?.txt"),
                PathBuf::from("/tmp/docs"),
            ];
            assert_eq!(
                file_url(&paths[0]),
                "file:///tmp/a%20b/%C3%A4%20%231%25%3F.txt"
            );
            let pasteboard = NSPasteboard::pasteboardWithUniqueName();
            assert!(write_files(&pasteboard, &paths));
            assert!(matches!(
                file_urls(&pasteboard).as_ref().map(ClipboardItem::entries),
                Some([ClipboardEntry::ExternalPaths(read)]) if read.paths() == paths
            ));
            let text = pasteboard.stringForType(&NSString::from_str("public.utf8-plain-text"));
            assert_eq!(
                text.map(|text| text.to_string()),
                Some(super::super::paths_as_text(&paths))
            );
            assert!(!write_files(&pasteboard, &[]));
            pasteboard.clearContents();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_files_use_the_path_entries_alongside_text() {
        let paths = [
            PathBuf::from("/tmp/first"),
            PathBuf::from("/tmp/second file"),
        ];
        let item = ClipboardItem {
            entries: vec![
                ClipboardEntry::String(ClipboardString::new("second file".into())),
                ClipboardEntry::ExternalPaths(ExternalPaths(paths.iter().cloned().collect())),
            ],
        };
        assert!(clipboard_paths(&item).eq(paths.iter()));
        let text = ClipboardItem::new_string("/tmp/second file".into());
        assert!(clipboard_paths(&text).next().is_none());
    }

    #[test]
    fn copied_files_are_offered_as_text_and_files() {
        let paths = [PathBuf::from("/repo/a.txt"), PathBuf::from("/repo/docs")];
        let item = files_item(&paths);
        assert_eq!(item.text().as_deref(), Some("/repo/a.txt\n/repo/docs"));
        assert!(clipboard_paths(&item).eq(paths.iter()));
        assert!(holds_copied_files(&item, &paths));
        assert!(!holds_copied_files(&item, &paths[..1]));
        assert!(!holds_copied_files(&files_item(&[]), &[]));
        let finder = ClipboardItem {
            entries: vec![
                ClipboardEntry::String(ClipboardString::new("a.txt".into())),
                ClipboardEntry::ExternalPaths(ExternalPaths(paths[..1].iter().cloned().collect())),
            ],
        };
        assert!(!holds_copied_files(&finder, &paths[..1]));
    }
}
