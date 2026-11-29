//! Pixel-size helpers for image preview documents.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use image::ImageReader;

use crate::FileKind;

/// Width and height of a raster image in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PixelSize {
    /// Horizontal size in pixels.
    pub width: u32,
    /// Vertical size in pixels.
    pub height: u32,
}

impl PixelSize {
    /// Creates a pixel size from width and height.
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Formats as `WIDTHxHEIGHT` using the multiplication sign (e.g. `1920×1080`).
    #[must_use]
    pub fn format(self) -> String {
        format!("{}×{}", self.width, self.height)
    }
}

/// Reads width/height from image headers without a full pixel decode.
///
/// Returns [`None`] for SVG, missing files, or unsupported formats.
#[must_use]
pub fn read_pixel_size(path: &Path) -> Option<PixelSize> {
    if FileKind::is_svg_path(path) {
        return None;
    }
    let file = File::open(path).ok()?;
    let reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    Some(PixelSize::new(width, height))
}

/// Image toolbar label: `1920×1080 · 1.2 KB` or just the byte size.
#[must_use]
pub fn format_image_size_label(pixel_size: Option<PixelSize>, byte_size: u64) -> String {
    let bytes = FileKind::format_byte_size(byte_size);
    match pixel_size {
        Some(size) => format!("{} · {bytes}", size.format()),
        None => bytes,
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use tempfile::tempdir;

    use super::{PixelSize, format_image_size_label, read_pixel_size};

    #[test]
    fn formats_pixel_size_and_combined_label() {
        assert_eq!(PixelSize::new(1920, 1080).format(), "1920×1080");
        assert_eq!(
            format_image_size_label(Some(PixelSize::new(16, 16)), 512),
            "16×16 · 512 B"
        );
        assert_eq!(format_image_size_label(None, 1536), "1.5 KB");
    }

    #[test]
    fn reads_png_dimensions_from_header() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("preview.png");
        #[rustfmt::skip]
        let png: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
            0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
            0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
            0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xA7, 0x35, 0x81, 0x84, 0x00, 0x00, 0x00,
            0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        fs::write(&path, png)?;
        assert_eq!(read_pixel_size(&path), Some(PixelSize::new(1, 1)));
        Ok(())
    }

    #[test]
    fn skips_svg_and_missing_paths() {
        assert_eq!(read_pixel_size(std::path::Path::new("logo.svg")), None);
        assert_eq!(
            read_pixel_size(std::path::Path::new("/definitely/missing/file.png")),
            None
        );
    }
}
