use std::fs;
use std::path::Path;

use creso_extension_api::image::{ImageSize, RasterFormat, ResizeSettings};
use image::codecs::png::CompressionType;
use image::imageops::{FilterType, resize};
use image::{DynamicImage, ImageBuffer, Pixel, Primitive};

use super::{EditError, Encoding, Loaded, dimensions, load, save};

pub(super) fn export(
    source: &Path,
    output: &Path,
    format: RasterFormat,
    settings: ResizeSettings,
) -> Result<(), EditError> {
    let Loaded { image, profile } = load(source, format)?;
    let original = dimensions(&image);
    let target = settings
        .output_size(original, format)
        .ok_or(EditError::Resize)?;
    let image = if original == target {
        image
    } else {
        resample(image, target)
    };
    let encoding = settings
        .jpeg_quality
        .map_or(Encoding::Png(CompressionType::Best), Encoding::Jpeg);
    save(&image, output, encoding, profile)?;

    if original == target && fs::metadata(output)?.len() >= fs::metadata(source)?.len() {
        return Err(EditError::AlreadyCompressed);
    }
    Ok(())
}

fn resample(image: DynamicImage, target: ImageSize) -> DynamicImage {
    match image {
        DynamicImage::ImageLumaA8(pixels) => {
            DynamicImage::ImageLumaA8(resize_alpha(pixels, target))
        }
        DynamicImage::ImageLumaA16(pixels) => {
            DynamicImage::ImageLumaA16(resize_alpha(pixels, target))
        }
        DynamicImage::ImageRgba8(pixels) => DynamicImage::ImageRgba8(resize_alpha(pixels, target)),
        DynamicImage::ImageRgba16(pixels) => {
            DynamicImage::ImageRgba16(resize_alpha(pixels, target))
        }
        image => image.resize_exact(target.width, target.height, FilterType::Triangle),
    }
}

fn resize_alpha<P>(
    mut image: ImageBuffer<P, Vec<P::Subpixel>>,
    target: ImageSize,
) -> ImageBuffer<P, Vec<P::Subpixel>>
where
    P: Pixel + 'static,
    P::Subpixel: TryFrom<u32>,
    u32: From<P::Subpixel>,
{
    // Transparent pixels must not tint visible neighbors during interpolation.
    map_alpha(&mut image, |value, alpha, max| {
        (value * alpha + max / 2) / max
    });
    let mut image = resize(&image, target.width, target.height, FilterType::Triangle);
    map_alpha(&mut image, |value, alpha, max| {
        (value * max + alpha / 2)
            .checked_div(alpha)
            .unwrap_or_default()
    });
    image
}

fn map_alpha<P>(image: &mut ImageBuffer<P, Vec<P::Subpixel>>, map: impl Fn(u32, u32, u32) -> u32)
where
    P: Pixel + 'static,
    P::Subpixel: TryFrom<u32>,
    u32: From<P::Subpixel>,
{
    let max_value = P::Subpixel::DEFAULT_MAX_VALUE;
    let max = u32::from(max_value);
    for pixel in image.pixels_mut() {
        if let Some((alpha, channels)) = pixel.channels_mut().split_last_mut() {
            let alpha = u32::from(*alpha);
            for channel in channels {
                let value = map(u32::from(*channel), alpha, max);
                *channel = P::Subpixel::try_from(value).unwrap_or(max_value);
            }
        }
    }
}
