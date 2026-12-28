//! Every image format the engine names has to be switched on in the `image` crate. A missing one
//! still compiles and fails only once somebody opens or pastes such a picture.

use std::{io::Cursor, sync::Arc};

use creso_kit_engine::{Image, ImageFormat, SvgRenderer, size};
use image::{DynamicImage, ImageFormat as Codec, Rgb, RgbImage};

fn encoded(codec: Codec) -> Vec<u8> {
    let mut picture = DynamicImage::ImageRgb8(RgbImage::from_pixel(4, 2, Rgb([200, 40, 90])));
    if codec == Codec::Ico {
        // The PNG inside an icon has to have an alpha channel.
        picture = picture.to_rgba8().into();
    }
    let mut bytes = Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, codec)
        .unwrap_or_else(|error| panic!("{codec:?} should encode: {error}"));
    bytes.into_inner()
}

#[test]
fn every_image_format_decodes() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"/>"#;
    for (format, bytes) in [
        (ImageFormat::Png, encoded(Codec::Png)),
        (ImageFormat::Jpeg, encoded(Codec::Jpeg)),
        (ImageFormat::Webp, encoded(Codec::WebP)),
        (ImageFormat::Gif, encoded(Codec::Gif)),
        (ImageFormat::Svg, svg.to_vec()),
        (ImageFormat::Bmp, encoded(Codec::Bmp)),
        (ImageFormat::Tiff, encoded(Codec::Tiff)),
        (ImageFormat::Ico, encoded(Codec::Ico)),
        (ImageFormat::Pnm, encoded(Codec::Pnm)),
    ] {
        let decoded = Image::from_bytes(format, bytes)
            .to_image_data(SvgRenderer::new(Arc::new(())))
            .unwrap_or_else(|error| panic!("{format:?} should decode: {error}"));
        // Vector pictures are drawn at twice their size, to look sharp when they are scaled.
        let scale = if format == ImageFormat::Svg { 2 } else { 1 };
        let expected = size((4 * scale).into(), (2 * scale).into());
        assert_eq!(decoded.size(0), expected, "{format:?}");
    }
}
