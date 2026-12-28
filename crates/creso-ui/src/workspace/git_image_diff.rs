//! Raster image comparison for Git changes (added / modified / deleted).

use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use creso_git::ImageDiffBytes;
use creso_kit::{Image, ImageFormat};

use crate::git_panel::ActiveImageDiff;

/// Maps a path extension to a GPUI [`ImageFormat`] for Git image diffs.
///
/// Returns `None` for SVG (text-diffable), AVIF, and non-image paths.
pub(crate) fn raster_image_format_from_path(path: &Path) -> Option<ImageFormat> {
    let ext = path.extension()?.to_str()?;
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        "bmp" => Some(ImageFormat::Bmp),
        "tif" | "tiff" => Some(ImageFormat::Tiff),
        "ico" => Some(ImageFormat::Ico),
        _ => None,
    }
}

/// Fingerprint of old/new image bytes for live diff refresh.
pub(crate) fn image_diff_content_fingerprint(bytes: &ImageDiffBytes) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.old.hash(&mut hasher);
    bytes.new.hash(&mut hasher);
    hasher.finish()
}

/// Builds GPUI images from Git image-diff bytes using `rel_path` for format detection.
pub(crate) fn images_from_diff_bytes(
    rel_path: &str,
    bytes: ImageDiffBytes,
) -> Option<ActiveImageDiff> {
    let format = raster_image_format_from_path(Path::new(rel_path))?;
    if bytes.is_empty() {
        return None;
    }
    let old = bytes
        .old
        .map(|data| Arc::new(Image::from_bytes(format, data)));
    let new = bytes
        .new
        .map(|data| Arc::new(Image::from_bytes(format, data)));
    Some(ActiveImageDiff { old, new })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use creso_git::ImageDiffBytes;
    use creso_kit::ImageFormat;

    use super::{
        image_diff_content_fingerprint, images_from_diff_bytes, raster_image_format_from_path,
    };

    #[test]
    fn detects_supported_raster_formats_and_skips_svg() {
        assert_eq!(
            raster_image_format_from_path(Path::new("a.PNG")),
            Some(ImageFormat::Png)
        );
        assert_eq!(
            raster_image_format_from_path(Path::new("b.jpeg")),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(raster_image_format_from_path(Path::new("icon.svg")), None);
        assert_eq!(raster_image_format_from_path(Path::new("main.rs")), None);
        assert_eq!(raster_image_format_from_path(Path::new("shot.avif")), None);
    }

    #[test]
    fn fingerprint_changes_with_bytes_and_images_decode() {
        let first = ImageDiffBytes {
            old: Some(vec![1, 2, 3]),
            new: Some(vec![4, 5, 6]),
        };
        let same = first.clone();
        let second = ImageDiffBytes {
            old: Some(vec![1, 2, 3]),
            new: Some(vec![7, 8, 9]),
        };
        assert_eq!(
            image_diff_content_fingerprint(&first),
            image_diff_content_fingerprint(&same)
        );
        assert_ne!(
            image_diff_content_fingerprint(&first),
            image_diff_content_fingerprint(&second)
        );

        let decoded = images_from_diff_bytes("shot.png", first);
        assert!(decoded.is_some_and(|img| img.old.is_some() && img.new.is_some()));
        assert!(images_from_diff_bytes("shot.svg", second).is_none());
        assert!(images_from_diff_bytes("shot.png", ImageDiffBytes::default()).is_none());
    }
}
