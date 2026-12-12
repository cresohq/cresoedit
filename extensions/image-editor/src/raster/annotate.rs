use std::path::Path;

use creso_extension_api::image::{Annotation, MAX_ANNOTATIONS, RasterFormat, annotation_width};
use image::codecs::png::CompressionType;
use image::{ColorType, DynamicImage, Pixel as _, Rgba};
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use super::{EditError, Encoding, Loaded, dimensions, load, save};

pub(super) fn export(
    source: &Path,
    output: &Path,
    format: RasterFormat,
    annotations: &[Annotation],
) -> Result<(), EditError> {
    let Loaded { image, profile } = load(source, format)?;
    let size = dimensions(&image);
    if annotations.is_empty()
        || annotations.len() > MAX_ANNOTATIONS
        || !annotations.iter().all(|mark| mark.fits(size))
    {
        return Err(EditError::Annotation);
    }
    let mut overlay = Pixmap::new(size.width, size.height).ok_or(EditError::Annotation)?;
    let width = annotation_width(size);
    let stroke = Stroke {
        width: to_f32(width),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    for mark in annotations {
        let points = mark.path(width);
        let Some(([x, y], rest)) = points.split_first() else {
            return Err(EditError::Annotation);
        };
        let mut path = PathBuilder::new();
        path.move_to(to_f32(*x), to_f32(*y));
        for &[x, y] in rest {
            path.line_to(to_f32(x), to_f32(y));
        }
        let path = path.finish().ok_or(EditError::Annotation)?;
        let mut paint = Paint::default();
        let [red, green, blue] = mark.color.rgb();
        paint.set_color_rgba8(red, green, blue, 255);
        overlay.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    let image = composite(image, &overlay);
    let encoding = match format {
        RasterFormat::Png => Encoding::Png(CompressionType::Fast),
        RasterFormat::Jpeg => {
            return save(
                &DynamicImage::ImageRgb8(image.into_rgb8()),
                output,
                Encoding::Jpeg(95),
                profile,
            );
        }
    };
    save(&image, output, encoding, profile)
}

fn composite(image: DynamicImage, overlay: &Pixmap) -> DynamicImage {
    match image.color() {
        ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16 => {
            let mut image = image.into_rgba16();
            for (pixel, mark) in image
                .pixels_mut()
                .zip(overlay.pixels())
                .filter(|(_, mark)| mark.alpha() > 0)
            {
                let mark = mark.demultiply();
                let rgba = [mark.red(), mark.green(), mark.blue(), mark.alpha()]
                    .map(|channel| u16::from(channel) * 257);
                pixel.blend(&Rgba(rgba));
            }
            DynamicImage::ImageRgba16(image)
        }
        _ => {
            let mut image = image.into_rgba8();
            for (pixel, mark) in image
                .pixels_mut()
                .zip(overlay.pixels())
                .filter(|(_, mark)| mark.alpha() > 0)
            {
                let mark = mark.demultiply();
                pixel.blend(&Rgba([mark.red(), mark.green(), mark.blue(), mark.alpha()]));
            }
            DynamicImage::ImageRgba8(image)
        }
    }
}

fn to_f32(value: f64) -> f32 {
    num_traits::cast(value).unwrap_or_default()
}
