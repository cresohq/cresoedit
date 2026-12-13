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
    /// PDF document shown by a paged-document extension.
    Pdf,
    /// Video file played in a video tab.
    Video,
    /// Raw bytes shown in a hex tab (a binary file, or a file the user opened as hex).
    Hex,
    /// An Excel workbook shown in the Creso Tables grid. Never detected from the path alone:
    /// without the extension, workbooks open as before.
    Workbook,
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
            _ => Self::Text,
        }
    }

    /// Returns `true` for image preview documents.
    pub const fn is_image(self) -> bool {
        matches!(self, Self::Image)
    }

    /// Returns `true` for PDF documents.
    pub const fn is_pdf(self) -> bool {
        matches!(self, Self::Pdf)
    }

    /// Returns `true` for video documents.
    pub const fn is_video(self) -> bool {
        matches!(self, Self::Video)
    }

    /// Returns `true` for hex documents.
    pub const fn is_hex(self) -> bool {
        matches!(self, Self::Hex)
    }

    /// Returns `true` for workbook documents.
    pub const fn is_workbook(self) -> bool {
        matches!(self, Self::Workbook)
    }

    /// Returns `true` for files shown by an extension's custom editor.
    pub const fn is_custom(self) -> bool {
        matches!(self, Self::Custom)
    }

    /// Returns `true` when `path` names an Excel workbook (`.xlsx`, `.xlsm`, or `.xls`).
    pub fn is_workbook_path(path: &Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["xlsx", "xlsm", "xls"]
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known))
            })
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
        assert!(FileKind::is_workbook_path(Path::new("Budget.XLSX")));
        assert!(FileKind::is_workbook_path(Path::new("macros.xlsm")));
        assert!(FileKind::is_workbook_path(Path::new("old.xls")));
        assert!(!FileKind::is_workbook_path(Path::new("data.csv")));
        assert_eq!(
            FileKind::from_path(Path::new("Budget.xlsx")),
            FileKind::Text
        );
        assert_eq!(FileKind::format_byte_size(512), "512 B");
        assert_eq!(FileKind::format_byte_size(1536), "1.5 KB");
        assert_eq!(FileKind::format_byte_size(2 * 1024 * 1024), "2.0 MB");
    }
}
