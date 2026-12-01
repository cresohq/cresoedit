use std::fs::File;
use std::io::{BufReader, BufWriter, Write as _};
use std::path::Path;

use creso_extension_api::image::{ImageRequest, ImageResponse, ImageSize, RasterFormat};
use image::codecs::{jpeg::JpegEncoder, png::PngDecoder};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use thiserror::Error;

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
            let image = load(&source, format)?;
            let size = dimensions(&image);
            let thumbnail = if size.width.max(size.height) > PREVIEW_EDGE {
                image.thumbnail(PREVIEW_EDGE, PREVIEW_EDGE)
            } else {
                image
            };
            let preview_size = dimensions(&thumbnail);
            save(&thumbnail, &preview, RasterFormat::Png)?;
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
            let image = load(&source, format)?;
            if !selection.fits(dimensions(&image)) {
                return Err(EditError::Selection);
            }
            let crop = image.crop_imm(selection.x, selection.y, selection.width, selection.height);
            save(&crop, &output, format)?;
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

fn load(path: &Path, format: RasterFormat) -> Result<DynamicImage, EditError> {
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

fn decode(mut decoder: impl ImageDecoder) -> Result<DynamicImage, EditError> {
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(EditError::TooLarge);
    }
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn save(image: &DynamicImage, path: &Path, format: RasterFormat) -> Result<(), EditError> {
    let mut file = BufWriter::new(File::create(path)?);
    match format {
        RasterFormat::Png => image.write_to(&mut file, ImageFormat::Png)?,
        RasterFormat::Jpeg => JpegEncoder::new_with_quality(&mut file, 92).encode_image(image)?,
    }
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests;
