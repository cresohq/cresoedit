//! Drawing one annotation into the pixels. Only the box the stroke covers is rasterized, so an
//! annotation costs the same on a small and on a 40-megapixel image.

use image::{ColorType, DynamicImage, Pixel as _, Rgba};
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use super::{EditError, dimensions};
use crate::annotation::{Annotation, annotation_width};

/// `image` with `mark` drawn on it. Grayscale and 8-bit images become RGBA so the color shows;
/// 16-bit images stay 16-bit.
pub(crate) fn draw(image: DynamicImage, mark: Annotation) -> Result<DynamicImage, EditError> {
    let size = dimensions(&image);
    if !mark.fits(size) {
        return Err(EditError::Annotation);
    }
    let width = annotation_width(size);
    let [left, top, right, bottom] = mark.bounds(width);
    let clamp = |value: f64, limit: u32| -> u32 {
        num_traits::cast::<f64, u32>(value.clamp(0.0, f64::from(limit))).unwrap_or(0)
    };
    let (x0, y0) = (
        clamp(left.floor(), size.width),
        clamp(top.floor(), size.height),
    );
    let (x1, y1) = (
        clamp(right.ceil(), size.width),
        clamp(bottom.ceil(), size.height),
    );
    let mut overlay =
        Pixmap::new(x1.saturating_sub(x0), y1.saturating_sub(y0)).ok_or(EditError::Annotation)?;
    let points = mark.path(width, 128);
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
    let stroke = Stroke {
        width: to_f32(width),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let shift = Transform::from_translate(-to_f32(f64::from(x0)), -to_f32(f64::from(y0)));
    overlay.stroke_path(&path, &paint, &stroke, shift, None);
    Ok(composite(image, &overlay, x0, y0))
}

/// Blends `overlay` onto `image` with its top-left corner at `x, y`.
fn composite(image: DynamicImage, overlay: &Pixmap, x: u32, y: u32) -> DynamicImage {
    let marks = (0..overlay.height()).flat_map(|row| {
        (0..overlay.width()).filter_map(move |column| {
            let index = usize::try_from(row * overlay.width() + column).ok()?;
            let mark = overlay.pixels().get(index)?;
            (mark.alpha() > 0).then(|| {
                let mark = mark.demultiply();
                (
                    x + column,
                    y + row,
                    [mark.red(), mark.green(), mark.blue(), mark.alpha()],
                )
            })
        })
    });
    match image.color() {
        ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16 => {
            let mut image = image.into_rgba16();
            for (x, y, rgba) in marks {
                if let Some(pixel) = image.get_pixel_mut_checked(x, y) {
                    pixel.blend(&Rgba(rgba.map(|channel| u16::from(channel) * 257)));
                }
            }
            DynamicImage::ImageRgba16(image)
        }
        _ => {
            let mut image = image.into_rgba8();
            for (x, y, rgba) in marks {
                if let Some(pixel) = image.get_pixel_mut_checked(x, y) {
                    pixel.blend(&Rgba(rgba));
                }
            }
            DynamicImage::ImageRgba8(image)
        }
    }
}

fn to_f32(value: f64) -> f32 {
    num_traits::cast(value).unwrap_or_default()
}
