//! Decoding and encoding PNG and JPEG files: EXIF orientation, size limits, and the embedded
//! color profile, which edited files keep when it still fits the pixels.

use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;

use image::codecs::{
    jpeg::JpegEncoder,
    png::{CompressionType, FilterType, PngDecoder, PngEncoder},
};
use image::{DynamicImage, ImageDecoder, ImageEncoder as _, ImageFormat, ImageReader, Limits};
use thiserror::Error;

use crate::types::{ImageSize, RasterFormat};

pub(crate) mod annotate;
pub(crate) mod resize;

/// Largest image the editor opens, in pixels.
const MAX_PIXELS: u64 = 40_000_000;

/// Why an edit, an open or a save failed. Shown to the user.
#[derive(Debug, Error)]
pub(crate) enum EditError {
    #[error("This image is too large to edit (limit: 40 megapixels)")]
    TooLarge,
    #[error("Animated PNGs cannot be edited")]
    Animated,
    #[error("Only PNG and JPEG images can be edited")]
    Format,
    #[error("Choose a .{0} file name to keep the image's format")]
    TargetFormat(&'static str),
    #[error("Select a region inside the image")]
    Selection,
    #[error("Invalid resize settings")]
    Resize,
    #[error("The copy would be no smaller at these settings.")]
    AlreadyCompressed,
    #[error("Invalid image annotation")]
    Annotation,
    #[error("Too many edits. Undo some or reopen the image to continue")]
    TooManyEdits,
    #[error("{0}")]
    Image(#[from] image::ImageError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// Pixel size of `image`.
pub(crate) fn dimensions(image: &DynamicImage) -> ImageSize {
    ImageSize {
        width: image.width(),
        height: image.height(),
    }
}

/// A decoded image together with its embedded ICC color profile.
pub(crate) struct Loaded {
    pub(crate) image: DynamicImage,
    pub(crate) profile: Option<Vec<u8>>,
}

/// Decodes `path` in `format` and turns it upright by its EXIF orientation.
pub(crate) fn load(path: &Path, format: RasterFormat) -> Result<Loaded, EditError> {
    let file = BufReader::new(File::open(path)?);
    let mut limits = Limits::default();
    let max_edge = u32::try_from(MAX_PIXELS).map_err(|_| EditError::TooLarge)?;
    limits.max_image_width = Some(max_edge);
    limits.max_image_height = Some(max_edge);
    match format {
        RasterFormat::Png => {
            let decoder = PngDecoder::with_limits(file, limits)?;
            if decoder.is_apng()? {
                return Err(EditError::Animated);
            }
            decode(decoder)
        }
        RasterFormat::Jpeg => {
            let mut reader = ImageReader::with_format(file, ImageFormat::Jpeg);
            reader.limits(limits);
            decode(reader.into_decoder()?)
        }
    }
}

fn decode(mut decoder: impl ImageDecoder) -> Result<Loaded, EditError> {
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(EditError::TooLarge);
    }
    let orientation = decoder.orientation()?;
    // A damaged profile must not block the edit; the file is saved without one.
    let profile = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(Loaded { image, profile })
}

/// Whether an ICC profile describes the color model `image` is stored in.
///
/// A profile is only valid for matching data: an RGB profile in a grayscale file (or a gray one
/// after annotations turned the image into color) is rejected or misread by viewers, and CMYK
/// sources are decoded to RGB.
pub(crate) fn profile_fits(profile: &[u8], image: &DynamicImage) -> bool {
    // Bytes 16..20 of the ICC header hold the data color space signature.
    match profile.get(16..20) {
        Some(b"RGB ") => image.color().has_color(),
        Some(b"GRAY") => !image.color().has_color(),
        _ => false,
    }
}

/// How a file is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
    /// PNG at a compression level.
    Png(CompressionType),
    /// JPEG at a quality from 1 to 100.
    Jpeg(u8),
}

/// Encodes `image`, embedding `profile` when it fits the encoded pixels.
pub(crate) fn encode(
    image: &DynamicImage,
    encoding: Encoding,
    profile: Option<&[u8]>,
) -> Result<Vec<u8>, EditError> {
    // JPEG has no alpha channel: annotated images are RGBA in memory.
    let flat;
    let image = if matches!(encoding, Encoding::Jpeg(_)) && image.color().has_alpha() {
        flat = if image.color().has_color() {
            DynamicImage::ImageRgb8(image.to_rgb8())
        } else {
            DynamicImage::ImageLuma8(image.to_luma8())
        };
        &flat
    } else {
        image
    };
    let profile = profile
        .filter(|profile| profile_fits(profile, image))
        .map(<[u8]>::to_vec);
    let mut bytes = Cursor::new(Vec::new());
    match encoding {
        Encoding::Png(level) => {
            let mut encoder = PngEncoder::new_with_quality(&mut bytes, level, FilterType::Adaptive);
            if let Some(profile) = profile {
                // Losing the profile is better than failing the save.
                let _unsupported = encoder.set_icc_profile(profile);
            }
            image.write_with_encoder(encoder)?;
        }
        Encoding::Jpeg(quality) => {
            let mut encoder = JpegEncoder::new_with_quality(&mut bytes, quality);
            if let Some(profile) = profile {
                let _unsupported = encoder.set_icc_profile(profile);
            }
            encoder.encode_image(image)?;
        }
    }
    Ok(bytes.into_inner())
}

#[cfg(test)]
pub(crate) mod tests;
