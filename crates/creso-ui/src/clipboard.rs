//! Native clipboard representations used by the agent prompt and Explorer.

use std::path::PathBuf;

use gpui_kit::{App, ClipboardEntry, ClipboardItem};

pub(crate) fn clipboard_paths(item: &ClipboardItem) -> impl Iterator<Item = &PathBuf> {
    item.entries().iter().flat_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => paths.paths(),
        _ => &[],
    })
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

    use gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths, Image, ImageFormat};
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::{NSString, NSURL};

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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{ClipboardString, ExternalPaths};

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
}
