use std::io::BufWriter;

use creso_extension_api::image::ImageSelection;
use image::{Rgb, RgbImage, Rgba, RgbaImage};

use super::*;

#[test]
fn crops_png_pixels_and_preserves_alpha() -> Result<(), EditError> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let output = directory.path().join("output");
    let mut image = RgbaImage::from_pixel(5, 4, Rgba([0, 0, 0, 0]));
    let pixel = Rgba([120, 45, 28, 140]);
    image.put_pixel(2, 1, pixel);
    save(
        &DynamicImage::ImageRgba8(image),
        &source,
        Encoding::Png(CompressionType::Fast),
        None,
    )?;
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
    let cropped = load(&output, RasterFormat::Png)?.image.into_rgba8();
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
    let pixels = load(&preview, RasterFormat::Png)?.image.into_luma8();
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
    let cropped = load(&output, RasterFormat::Jpeg)?.image.into_luma8();
    assert_eq!(cropped.dimensions(), (6, 10));
    assert!(cropped.pixels().all(|pixel| pixel.0 == [255]));
    Ok(())
}

#[test]
fn png_compression_at_full_size_preserves_pixels() -> Result<(), EditError> {
    use creso_extension_api::image::ResizeSettings;

    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let output = directory.path().join("output");
    let image = RgbaImage::from_pixel(120, 80, Rgba([40, 20, 200, 190]));
    save(
        &DynamicImage::ImageRgba8(image.clone()),
        &source,
        Encoding::Png(CompressionType::Uncompressed),
        None,
    )?;

    let compress = |source, output| ImageRequest::Resize {
        command: "resize".into(),
        source,
        output,
        format: RasterFormat::Png,
        settings: ResizeSettings {
            scale_percent: 100,
            jpeg_quality: None,
        },
    };
    assert!(matches!(
        respond(compress(source.clone(), output.clone()))?,
        ImageResponse::Saved
    ));
    assert_eq!(load(&output, RasterFormat::Png)?.image.into_rgba8(), image);
    assert!(output.metadata()?.len() < source.metadata()?.len());

    let retry = directory.path().join("retry");
    assert!(matches!(
        respond(compress(output, retry)),
        Err(EditError::AlreadyCompressed)
    ));
    Ok(())
}

#[test]
fn png_resize_does_not_bleed_color_from_transparent_pixels() -> Result<(), EditError> {
    use creso_extension_api::image::ResizeSettings;

    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let output = directory.path().join("output");
    let image = RgbaImage::from_fn(20, 10, |x, _| {
        if x % 2 == 0 {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 0, 255, 0])
        }
    });
    save(
        &DynamicImage::ImageRgba8(image),
        &source,
        Encoding::Png(CompressionType::Fast),
        None,
    )?;
    respond(ImageRequest::Resize {
        command: "resize".into(),
        source,
        output: output.clone(),
        format: RasterFormat::Png,
        settings: ResizeSettings {
            scale_percent: 50,
            jpeg_quality: None,
        },
    })?;
    let resized = load(&output, RasterFormat::Png)?.image.into_rgba8();
    assert_eq!(resized.dimensions(), (10, 5));
    assert!(resized.pixels().all(|pixel| {
        let [red, green, blue, alpha] = pixel.0;
        red == 255 && green == 0 && blue == 0 && (1..255).contains(&alpha)
    }));
    Ok(())
}

#[test]
fn jpeg_quality_changes_the_exported_file_size() -> Result<(), EditError> {
    use creso_extension_api::image::ResizeSettings;

    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let high = directory.path().join("high");
    let low = directory.path().join("low");
    let image = RgbImage::from_fn(300, 240, |x, y| {
        let pattern = (x ^ (y * 17)).to_le_bytes();
        let [red, green, blue, _] = pattern;
        Rgb([red, green, blue])
    });
    save(
        &DynamicImage::ImageRgb8(image),
        &source,
        Encoding::Jpeg(100),
        None,
    )?;

    for (quality, output) in [(95, high.clone()), (30, low.clone())] {
        respond(ImageRequest::Resize {
            command: "resize".into(),
            source: source.clone(),
            output: output.clone(),
            format: RasterFormat::Jpeg,
            settings: ResizeSettings {
                scale_percent: 60,
                jpeg_quality: Some(quality),
            },
        })?;
        let jpeg = load(&output, RasterFormat::Jpeg)?.image;
        assert_eq!((jpeg.width(), jpeg.height()), (180, 144));
    }
    assert!(low.metadata()?.len() < high.metadata()?.len());
    Ok(())
}

#[test]
fn annotation_exports_all_shapes_and_preserves_unmarked_png_pixels() -> Result<(), EditError> {
    use creso_extension_api::image::{Annotation, AnnotationColor, AnnotationShape};
    use image::{ImageBuffer, Rgba};

    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let output = directory.path().join("output");
    let original = Rgba([123_u16, 456, 789, 900]);
    let image = ImageBuffer::from_pixel(100, 100, original);
    save(
        &DynamicImage::ImageRgba16(image),
        &source,
        Encoding::Png(CompressionType::Fast),
        None,
    )?;
    let marks = [
        Annotation {
            shape: AnnotationShape::Rectangle,
            color: AnnotationColor::Blue,
            start: [10, 10],
            end: [30, 30],
        },
        Annotation {
            shape: AnnotationShape::Circle,
            color: AnnotationColor::Yellow,
            start: [40, 40],
            end: [60, 60],
        },
        Annotation {
            shape: AnnotationShape::Arrow,
            color: AnnotationColor::Red,
            start: [70, 40],
            end: [90, 40],
        },
    ];
    assert!(matches!(
        respond(ImageRequest::Annotate {
            command: "annotate".into(),
            source,
            output: output.clone(),
            format: RasterFormat::Png,
            annotations: marks.to_vec(),
        })?,
        ImageResponse::Saved
    ));
    let image = load(&output, RasterFormat::Png)?.image.into_rgba16();
    assert_eq!(image.dimensions(), (100, 100));
    assert_eq!(image.get_pixel_checked(0, 0), Some(&original));
    assert_eq!(image.get_pixel_checked(20, 20), Some(&original));
    for (x, y, color) in [
        (20, 10, AnnotationColor::Blue),
        (50, 40, AnnotationColor::Yellow),
        (80, 40, AnnotationColor::Red),
    ] {
        let [red, green, blue] = color.rgb();
        let [red, green, blue] = [red, green, blue].map(|channel| u16::from(channel) * 257);
        assert_eq!(
            image.get_pixel_checked(x, y),
            Some(&Rgba([red, green, blue, u16::MAX]))
        );
    }
    Ok(())
}

/// A minimal ICC profile: a 128-byte header with the size and color space
/// signature filled in, followed by a recognizable payload.
fn icc_profile(space: [u8; 4]) -> Vec<u8> {
    let mut profile = vec![0; 160];
    if let Some(size) = profile.get_mut(..4) {
        size.copy_from_slice(&160_u32.to_be_bytes());
    }
    if let Some(signature) = profile.get_mut(16..20) {
        signature.copy_from_slice(&space);
    }
    if let Some(payload) = profile.get_mut(128..) {
        payload
            .iter_mut()
            .zip(0_u8..)
            .for_each(|(byte, value)| *byte = value);
    }
    profile
}

fn edits(source: &Path, output: &Path, format: RasterFormat) -> Vec<ImageRequest> {
    use creso_extension_api::image::{
        Annotation, AnnotationColor, AnnotationShape, ResizeSettings,
    };

    vec![
        ImageRequest::Transform {
            command: "crop".into(),
            source: source.to_path_buf(),
            output: output.to_path_buf(),
            format,
            selection: ImageSelection {
                x: 4,
                y: 4,
                width: 20,
                height: 16,
            },
        },
        ImageRequest::Resize {
            command: "resize".into(),
            source: source.to_path_buf(),
            output: output.to_path_buf(),
            format,
            settings: ResizeSettings {
                scale_percent: 50,
                jpeg_quality: (format == RasterFormat::Jpeg).then_some(80),
            },
        },
        ImageRequest::Annotate {
            command: "annotate".into(),
            source: source.to_path_buf(),
            output: output.to_path_buf(),
            format,
            annotations: vec![Annotation {
                shape: AnnotationShape::Rectangle,
                color: AnnotationColor::Red,
                start: [5, 5],
                end: [30, 20],
            }],
        },
    ]
}

#[test]
fn crop_resize_and_annotate_keep_the_color_profile() -> Result<(), EditError> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let output = directory.path().join("output");
    let profile = icc_profile(*b"RGB ");
    let image = RgbImage::from_fn(40, 32, |x, y| {
        let [red, green, ..] = (x * 6 + y).to_le_bytes();
        Rgb([red, green, 90])
    });
    for (format, encoding) in [
        (RasterFormat::Png, Encoding::Png(CompressionType::Fast)),
        (RasterFormat::Jpeg, Encoding::Jpeg(95)),
    ] {
        save(
            &DynamicImage::ImageRgb8(image.clone()),
            &source,
            encoding,
            Some(profile.clone()),
        )?;
        assert_eq!(load(&source, format)?.profile.as_ref(), Some(&profile));
        for edit in edits(&source, &output, format) {
            assert!(matches!(respond(edit)?, ImageResponse::Saved));
            assert_eq!(load(&output, format)?.profile.as_ref(), Some(&profile));
        }
    }
    Ok(())
}

#[test]
fn edits_without_a_profile_write_none_and_mismatched_profiles_are_dropped() -> Result<(), EditError>
{
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    let output = directory.path().join("output");
    let gray = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(40, 32, image::Luma([80])));

    save(&gray, &source, Encoding::Jpeg(95), None)?;
    for edit in edits(&source, &output, RasterFormat::Jpeg) {
        respond(edit)?;
        assert_eq!(load(&output, RasterFormat::Jpeg)?.profile, None);
    }

    // A gray profile stays on gray copies but not on annotated (color) ones.
    let profile = icc_profile(*b"GRAY");
    save(
        &gray,
        &source,
        Encoding::Png(CompressionType::Fast),
        Some(profile.clone()),
    )?;
    let [crop, resize, annotate] =
        <[ImageRequest; 3]>::try_from(edits(&source, &output, RasterFormat::Png))
            .map_err(|_| EditError::Command)?;
    for edit in [crop, resize] {
        respond(edit)?;
        assert_eq!(
            load(&output, RasterFormat::Png)?.profile.as_ref(),
            Some(&profile)
        );
    }
    respond(annotate)?;
    let annotated = load(&output, RasterFormat::Png)?;
    assert!(annotated.image.color().has_color());
    assert_eq!(annotated.profile, None);
    Ok(())
}

#[test]
fn profiles_only_fit_their_color_model() {
    let color = DynamicImage::ImageRgba8(RgbaImage::new(1, 1));
    let gray = DynamicImage::ImageLuma16(image::ImageBuffer::new(1, 1));
    assert!(profile_fits(&icc_profile(*b"RGB "), &color));
    assert!(!profile_fits(&icc_profile(*b"RGB "), &gray));
    assert!(profile_fits(&icc_profile(*b"GRAY"), &gray));
    assert!(!profile_fits(&icc_profile(*b"GRAY"), &color));
    assert!(!profile_fits(&icc_profile(*b"CMYK"), &color));
    assert!(!profile_fits(b"too short", &color));
}
