use std::io::BufWriter;

use creso_extension_api::image::ImageSelection;
use image::{ImageEncoder as _, Rgb, RgbImage, Rgba, RgbaImage};

use super::*;

#[test]
fn crops_png_pixels_and_preserves_alpha() -> Result<(), EditError> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let output = directory.path().join("output");
    let mut image = RgbaImage::from_pixel(5, 4, Rgba([0, 0, 0, 0]));
    let pixel = Rgba([120, 45, 28, 140]);
    image.put_pixel(2, 1, pixel);
    save(&DynamicImage::ImageRgba8(image), &source, RasterFormat::Png)?;
    let mut selection = ImageSelection {
        x: 2,
        y: 1,
        width: 2,
        height: 2,
    };
    let crop = |selection| ImageRequest::Transform {
        command: "crop".into(),
        source: source.clone(),
        output: output.clone(),
        format: RasterFormat::Png,
        selection,
    };
    assert!(matches!(respond(crop(selection))?, ImageResponse::Saved));
    let cropped = load(&output, RasterFormat::Png)?.into_rgba8();
    assert_eq!(cropped.dimensions(), (2, 2));
    assert_eq!(cropped.get_pixel_checked(0, 0), Some(&pixel));
    assert_eq!(cropped.get_pixel_checked(0, 1), Some(&Rgba([0, 0, 0, 0])));
    selection.x = u32::MAX;
    assert!(matches!(
        respond(crop(selection)),
        Err(EditError::Selection)
    ));
    Ok(())
}

#[test]
fn jpeg_preview_and_crop_use_the_same_exif_orientation() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let preview = directory.path().join("preview.png");
    let output = directory.path().join("output.jpg");

    // TIFF IFD with a single orientation tag (6 = rotate 90 degrees clockwise).
    let exif = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut file = BufWriter::new(File::create(&source)?);
    let mut encoder = JpegEncoder::new_with_quality(&mut file, 100);
    encoder.set_exif_metadata(exif.to_vec())?;
    let original = RgbImage::from_fn(24, 16, |_, y| {
        if y >= 8 {
            Rgb([255, 255, 255])
        } else {
            Rgb([0, 0, 0])
        }
    });
    encoder.encode_image(&original)?;
    file.flush()?;

    let prepared = respond(ImageRequest::Prepare {
        source: source.clone(),
        preview: preview.clone(),
        format: RasterFormat::Jpeg,
    })?;
    let size = ImageSize {
        width: 16,
        height: 24,
    };
    assert!(
        matches!(prepared, ImageResponse::Prepared { size: full, preview_size } if full == size && preview_size == size)
    );
    let pixels = load(&preview, RasterFormat::Png)?.into_luma8();
    assert!(
        pixels
            .get_pixel_checked(2, 4)
            .is_some_and(|pixel| pixel.0 == [255])
    );
    assert!(
        pixels
            .get_pixel_checked(13, 4)
            .is_some_and(|pixel| pixel.0 == [0])
    );

    assert!(matches!(
        respond(ImageRequest::Transform {
            command: "crop".into(),
            source,
            output: output.clone(),
            format: RasterFormat::Jpeg,
            selection: ImageSelection {
                x: 0,
                y: 0,
                width: 6,
                height: 10
            },
        })?,
        ImageResponse::Saved
    ));
    let cropped = load(&output, RasterFormat::Jpeg)?.into_luma8();
    assert_eq!(cropped.dimensions(), (6, 10));
    assert!(cropped.pixels().all(|pixel| pixel.0 == [255]));
    Ok(())
}
