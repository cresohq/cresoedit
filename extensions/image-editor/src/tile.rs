//! Drawing one canvas tile as raw RGBA: sharp pixels when zoomed in, averaged pixels when
//! zoomed out, so a large photo shown small does not shimmer.

use creso_extension_api::editors::{MAX_TILE_SIDE, TileParams};
use image::RgbaImage;

/// The RGBA bytes of the tile `params` asks for, or `None` for an invalid request.
pub(crate) fn render(pixels: &RgbaImage, params: &TileParams) -> Option<Vec<u8>> {
    let scale = f64::from(params.scale);
    if !scale.is_finite()
        || scale <= 0.0
        || params.width == 0
        || params.height == 0
        || params.width > MAX_TILE_SIDE
        || params.height > MAX_TILE_SIDE
        || pixels.width() == 0
        || pixels.height() == 0
    {
        return None;
    }
    let length = usize::try_from(u64::from(params.width) * u64::from(params.height) * 4).ok()?;
    let mut out = Vec::with_capacity(length);
    let columns: Vec<(u32, u32)> = (0..params.width)
        .map(|x| span(params.x.saturating_add(x), scale, pixels.width()))
        .collect();
    for y in 0..params.height {
        let (top, bottom) = span(params.y.saturating_add(y), scale, pixels.height());
        for &(left, right) in &columns {
            out.extend_from_slice(&average(pixels, left..right, top..bottom));
        }
    }
    Some(out)
}

/// The source pixels `[first, end)` that output pixel `pixel` covers at `scale`: one when
/// zoomed in, several when zoomed out. Never empty and never past `size`.
fn span(pixel: u32, scale: f64, size: u32) -> (u32, u32) {
    let last = f64::from(size - 1);
    let to_index = |value: f64| num_traits::cast::<f64, u32>(value.clamp(0.0, last)).unwrap_or(0);
    if scale >= 1.0 {
        let index = to_index(((f64::from(pixel) + 0.5) / scale).floor());
        return (index, index + 1);
    }
    let first = to_index((f64::from(pixel) / scale).floor());
    let end = to_index((f64::from(pixel + 1) / scale).ceil() - 1.0) + 1;
    (first, end.max(first + 1))
}

/// The mean of the pixels in the rectangle, with color weighted by alpha.
fn average(pixels: &RgbaImage, xs: std::ops::Range<u32>, ys: std::ops::Range<u32>) -> [u8; 4] {
    if xs.len() == 1 && ys.len() == 1 {
        return pixels
            .get_pixel_checked(xs.start, ys.start)
            .map_or([0; 4], |pixel| pixel.0);
    }
    let mut sums = [0_u64; 4];
    let mut count = 0_u64;
    for y in ys {
        for x in xs.clone() {
            if let Some(pixel) = pixels.get_pixel_checked(x, y) {
                let [red, green, blue, alpha] = pixel.0.map(u64::from);
                sums[0] += red * alpha;
                sums[1] += green * alpha;
                sums[2] += blue * alpha;
                sums[3] += alpha;
                count += 1;
            }
        }
    }
    let [red, green, blue, alpha] = sums;
    let channel =
        |sum: u64| u8::try_from(sum.checked_div(alpha).unwrap_or_default()).unwrap_or(u8::MAX);
    [
        channel(red),
        channel(green),
        channel(blue),
        u8::try_from(alpha.checked_div(count).unwrap_or_default()).unwrap_or(u8::MAX),
    ]
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    fn params(scale: f32, x: u32, y: u32, width: u32, height: u32) -> TileParams {
        TileParams {
            page: 0,
            scale,
            x,
            y,
            width,
            height,
            path: String::new(),
        }
    }

    fn checker() -> RgbaImage {
        RgbaImage::from_fn(4, 4, |x, y| {
            if (x + y) % 2 == 0 {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([0, 0, 0, 255])
            }
        })
    }

    #[test]
    fn zooming_in_repeats_pixels_and_zooming_out_averages_them() -> Result<(), &'static str> {
        let image = checker();
        let doubled = render(&image, &params(2.0, 2, 0, 2, 1)).ok_or("tile")?;
        // Output pixels 2 and 3 both show source pixel 1 of the first row (black).
        assert_eq!(doubled, [0, 0, 0, 255, 0, 0, 0, 255]);
        let halved = render(&image, &params(0.5, 0, 0, 2, 2)).ok_or("tile")?;
        assert_eq!(halved.len(), 16);
        assert!(halved.chunks(4).all(|pixel| pixel == [127, 127, 127, 255]));
        Ok(())
    }

    #[test]
    fn transparent_pixels_do_not_darken_averages() -> Result<(), &'static str> {
        let image = RgbaImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                Rgba([200, 0, 0, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let tile = render(&image, &params(0.5, 0, 0, 1, 1)).ok_or("tile")?;
        assert_eq!(tile, [200, 0, 0, 127]);
        Ok(())
    }

    #[test]
    fn tiles_past_the_edge_repeat_the_last_pixel_and_bad_requests_fail() {
        let image = checker();
        assert_eq!(
            render(&image, &params(1.0, 10, 10, 1, 1)),
            Some(vec![255, 255, 255, 255])
        );
        assert_eq!(render(&image, &params(0.0, 0, 0, 1, 1)), None);
        assert_eq!(render(&image, &params(1.0, 0, 0, 0, 1)), None);
        assert_eq!(
            render(&image, &params(1.0, 0, 0, MAX_TILE_SIDE + 1, 1)),
            None
        );
    }
}
