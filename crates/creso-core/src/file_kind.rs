//! High-level file content kind detection (text vs. binary viewers).

use std::path::Path;

/// Coarse content category used to pick the right viewer for an open file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FileKind {
    /// UTF-8 text edited in the rope-backed code editor.
    #[default]
    Text,
    /// Raster or vector image shown in the image preview pane.
    Image,
    /// PDF document. Never opened as text, even when it is pure ASCII: it goes the way of a
    /// binary file, to the extension editor that opens PDFs.
    Pdf,
    /// Video file played in a video tab.
    Video,
    /// Sound file played in the same kind of tab, without a picture.
    Audio,
    /// A file shown by an extension's custom editor, which reads and writes it itself. Never
    /// detected from the path alone: the editor chooses it from the installed extensions.
    Custom,
}

impl FileKind {
    /// Detects the content kind from a file path's extension.
    pub fn from_path(path: &Path) -> Self {
        let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
            return Self::Text;
        };

        match ext.to_ascii_lowercase().as_str() {
            "avif" | "bmp" | "gif" | "ico" | "jpeg" | "jpg" | "png" | "svg" | "tif" | "tiff"
            | "webp" => Self::Image,
            "pdf" => Self::Pdf,
            "mp4" | "m4v" | "webm" | "mov" | "mkv" => Self::Video,
            "mp3" | "wav" | "flac" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "aif" | "aiff"
            | "wma" => Self::Audio,
            _ => Self::Text,
        }
    }

    /// Returns `true` for image preview documents.
    pub const fn is_image(self) -> bool {
        matches!(self, Self::Image)
    }

    /// Returns `true` for video documents.
    pub const fn is_video(self) -> bool {
        matches!(self, Self::Video)
    }

    /// Returns `true` for files the media player opens (videos and sound files).
    pub const fn is_media(self) -> bool {
        matches!(self, Self::Video | Self::Audio)
    }

    /// Returns `true` for files shown by an extension's custom editor.
    pub const fn is_custom(self) -> bool {
        matches!(self, Self::Custom)
    }

    /// Returns `true` when a file of this kind at `path` opens with its text in the editor
    /// (plain text and SVG source). Raster images, PDFs, videos, sound files, and custom editors are
    /// shown by a viewer and keep no text.
    pub fn opens_as_text(self, path: &Path) -> bool {
        match self {
            Self::Text => true,
            Self::Image => Self::is_svg_path(path),
            Self::Pdf | Self::Video | Self::Audio | Self::Custom => false,
        }
    }

    /// The kind of a document of this kind after its file moved to `new_path`.
    ///
    /// The loaded form never changes with the name: a tab without text (`has_text` is `false`)
    /// stays the viewer it is until it is read again, so its empty placeholder is never taken as
    /// file contents. A tab with text follows the new name while that name still opens as text,
    /// and stays plain text otherwise.
    #[must_use]
    pub fn after_rename(self, has_text: bool, new_path: &Path) -> Self {
        if !has_text {
            return self;
        }
        let detected = Self::from_path(new_path);
        if detected.opens_as_text(new_path) {
            detected
        } else {
            Self::Text
        }
    }

    /// Returns `true` when `path` has an SVG extension.
    pub fn is_svg_path(path: &Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    }

    /// Returns `true` for non-SVG image paths (typically binary in Git diffs).
    pub fn is_raster_image_path(path: &Path) -> bool {
        Self::from_path(path).is_image() && !Self::is_svg_path(path)
    }

    /// Formats a byte length for status / preview footers (e.g. `1.2 KB`).
    pub fn format_byte_size(bytes: u64) -> String {
        const KIB: u64 = 1024;
        const MIB: u64 = KIB * 1024;
        const GIB: u64 = MIB * 1024;

        if bytes < KIB {
            return format!("{bytes} B");
        }

        let (value, unit) = if bytes < MIB {
            (bytes, "KB")
        } else if bytes < GIB {
            (bytes / KIB, "MB")
        } else {
            (bytes / MIB, "GB")
        };

        // One decimal place without floating conversion of the raw byte count.
        let whole = value / KIB;
        let tenths = ((value % KIB) * 10) / KIB;
        format!("{whole}.{tenths} {unit}")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::FileKind;

    #[test]
    fn detects_common_image_extensions() {
        let cases = [
            ("photo.jpg", FileKind::Image),
            ("photo.JPEG", FileKind::Image),
            ("shot.png", FileKind::Image),
            ("anim.gif", FileKind::Image),
            ("icon.webp", FileKind::Image),
            ("logo.svg", FileKind::Image),
            ("scan.tiff", FileKind::Image),
            ("badge.ico", FileKind::Image),
            ("paper.pdf", FileKind::Pdf),
            ("SCAN.PDF", FileKind::Pdf),
            ("clip.mp4", FileKind::Video),
            ("clip.M4V", FileKind::Video),
            ("talk.webm", FileKind::Video),
            ("phone.MOV", FileKind::Video),
            ("film.mkv", FileKind::Video),
            ("song.mp3", FileKind::Audio),
            ("BEEP.WAV", FileKind::Audio),
            ("voice.opus", FileKind::Audio),
            ("memo.m4a", FileKind::Audio),
            ("main.rs", FileKind::Text),
            ("README.md", FileKind::Text),
            ("Makefile", FileKind::Text),
        ];

        for (path, expected) in cases {
            assert_eq!(
                FileKind::from_path(Path::new(path)),
                expected,
                "path={path}"
            );
        }
    }

    #[test]
    fn detects_svg_paths_and_formats_sizes() {
        assert!(FileKind::is_svg_path(Path::new("icon.SVG")));
        assert!(!FileKind::is_svg_path(Path::new("icon.png")));
        assert!(FileKind::is_raster_image_path(Path::new("shot.PNG")));
        assert!(!FileKind::is_raster_image_path(Path::new("icon.svg")));
        assert!(!FileKind::is_raster_image_path(Path::new("main.rs")));
        assert!(FileKind::from_path(Path::new("a.mp4")).is_video());
        assert!(!FileKind::from_path(Path::new("a.mp4")).is_image());
        assert!(FileKind::Video.is_media() && FileKind::Audio.is_media());
        assert!(!FileKind::Audio.is_video() && !FileKind::Image.is_media());
        assert_eq!(
            FileKind::from_path(Path::new("Budget.xlsx")),
            FileKind::Text
        );
        assert_eq!(FileKind::format_byte_size(512), "512 B");
        assert_eq!(FileKind::format_byte_size(1536), "1.5 KB");
        assert_eq!(FileKind::format_byte_size(2 * 1024 * 1024), "2.0 MB");
    }

    #[test]
    fn renaming_keeps_the_loaded_form() {
        let rename = |kind: FileKind, has_text, to| kind.after_rename(has_text, Path::new(to));
        // Viewer tabs stay viewers whatever the new name says (#370).
        assert_eq!(rename(FileKind::Image, false, "shot.txt"), FileKind::Image);
        assert_eq!(rename(FileKind::Image, false, "shot.svg"), FileKind::Image);
        assert_eq!(rename(FileKind::Video, false, "clip.txt"), FileKind::Video);
        assert_eq!(rename(FileKind::Audio, false, "song.txt"), FileKind::Audio);
        assert_eq!(rename(FileKind::Custom, false, "doc.png"), FileKind::Custom);
        // Text tabs follow the name while it still opens as text.
        assert_eq!(rename(FileKind::Text, true, "logo.svg"), FileKind::Image);
        assert_eq!(rename(FileKind::Image, true, "logo.txt"), FileKind::Text);
        assert_eq!(rename(FileKind::Image, true, "logo.png"), FileKind::Text);
        assert_eq!(rename(FileKind::Text, true, "notes.pdf"), FileKind::Text);
        assert!(FileKind::Image.opens_as_text(Path::new("a.SVG")));
        assert!(!FileKind::Image.opens_as_text(Path::new("a.png")));
    }
}
