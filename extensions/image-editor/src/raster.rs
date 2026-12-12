use std::fs::File;
use std::io::{BufReader, BufWriter, Write as _};
use std::path::Path;

use creso_extension_api::image::{ImageRequest, ImageResponse, ImageSize, RasterFormat};
use image::codecs::{
    jpeg::JpegEncoder,
    png::{CompressionType, FilterType, PngDecoder, PngEncoder},
};
use image::{DynamicImage, ImageDecoder, ImageEncoder as _, ImageFormat, ImageReader, Limits};
use thiserror::Error;

mod annotate;
mod resize;

const PREVIEW_EDGE: u32 = 1600;
const MAX_PIXELS: u64 = 40_000_000;

#[derive(Debug, Error)]
pub(crate) enum EditError {
    #[error("This image is too large to edit (limit: 40 megapixels)")]
    TooLarge,
    #[error("Animated PNGs cannot be edited")]
    Animated,
    #[error("Select a region inside the image")]
    Selection,
    #[error("Invalid resize settings")]
    Resize,
    #[error("The copy would be no smaller at these settings.")]
    AlreadyCompressed,
    #[error("Invalid image annotation")]
    Annotation,
    #[error("Unknown image action")]
    Command,
    #[error("{0}")]
    Image(#[from] image::ImageError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

pub(crate) fn respond(request: ImageRequest) -> Result<ImageResponse, EditError> {
    match request {
        ImageRequest::Prepare {
            source,
            preview,
            format,
        } => {
            let Loaded { image, .. } = load(&source, format)?;
            let size = dimensions(&image);
            let thumbnail = if size.width.max(size.height) > PREVIEW_EDGE {
                image.thumbnail(PREVIEW_EDGE, PREVIEW_EDGE)
            } else {
                image
            };
            let preview_size = dimensions(&thumbnail);
            save(
                &thumbnail,
                &preview,
                Encoding::Png(CompressionType::Fast),
                None,
            )?;
            Ok(ImageResponse::Prepared { size, preview_size })
        }
        ImageRequest::Transform {
            command,
            source,
            output,
            format,
            selection,
        } => {
            if command != "crop" {
                return Err(EditError::Command);
            }
            let Loaded { image, profile } = load(&source, format)?;
            if !selection.fits(dimensions(&image)) {
                return Err(EditError::Selection);
            }
            let crop = image.crop_imm(selection.x, selection.y, selection.width, selection.height);
            let encoding = match format {
                RasterFormat::Png => Encoding::Png(CompressionType::Fast),
                RasterFormat::Jpeg => Encoding::Jpeg(92),
            };
            save(&crop, &output, encoding, profile)?;
            Ok(ImageResponse::Saved)
        }
        ImageRequest::Resize {
            command,
            source,
            output,
            format,
            settings,
        } => {
            if command != "resize" {
                return Err(EditError::Command);
            }
            resize::export(&source, &output, format, settings)?;
            Ok(ImageResponse::Saved)
        }
        ImageRequest::Annotate {
            command,
            source,
            output,
            format,
            annotations,
        } => {
            if command != "annotate" {
                return Err(EditError::Command);
            }
            annotate::export(&source, &output, format, &annotations)?;
            Ok(ImageResponse::Saved)
        }
    }
}

fn dimensions(image: &DynamicImage) -> ImageSize {
    ImageSize {
        width: image.width(),
        height: image.height(),
    }
}

/// A decoded source image together with its embedded ICC color profile.
struct Loaded {
    image: DynamicImage,
    profile: Option<Vec<u8>>,
}

fn load(path: &Path, format: RasterFormat) -> Result<Loaded, EditError> {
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
    // A damaged profile must not block the edit; the copy is saved without one.
    let profile = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(Loaded { image, profile })
}

/// Whether an ICC profile describes the color model `image` is stored in.
///
/// A profile is only valid for matching data: an RGB profile in a grayscale
/// file (or a gray one after annotations turned the image into color) is
/// rejected or misread by viewers, and CMYK sources are decoded to RGB.
fn profile_fits(profile: &[u8], image: &DynamicImage) -> bool {
    // Bytes 16..20 of the ICC header hold the data color space signature.
    match profile.get(16..20) {
        Some(b"RGB ") => image.color().has_color(),
        Some(b"GRAY") => !image.color().has_color(),
        _ => false,
    }
}

#[derive(Clone, Copy)]
enum Encoding {
    Png(CompressionType),
    Jpeg(u8),
}

/// Encodes `image` to `path`, embedding `profile` when it fits the image.
fn save(
    image: &DynamicImage,
    path: &Path,
    encoding: Encoding,
    profile: Option<Vec<u8>>,
) -> Result<(), EditError> {
    let profile = profile.filter(|profile| profile_fits(profile, image));
    let mut file = BufWriter::new(File::create(path)?);
    match encoding {
        Encoding::Png(level) => {
            let mut encoder = PngEncoder::new_with_quality(&mut file, level, FilterType::Adaptive);
            if let Some(profile) = profile {
                // Losing the profile is better than failing the edit.
                let _unsupported = encoder.set_icc_profile(profile);
            }
            image.write_with_encoder(encoder)?;
        }
        Encoding::Jpeg(quality) => {
            let mut encoder = JpegEncoder::new_with_quality(&mut file, quality);
            if let Some(profile) = profile {
                let _unsupported = encoder.set_icc_profile(profile);
            }
            encoder.encode_image(image)?;
        }
    }
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests;
