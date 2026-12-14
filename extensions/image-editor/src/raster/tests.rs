use std::io::Write as _;

use image::{Rgb, RgbImage, Rgba, RgbaImage};

use super::*;
use crate::annotation::{Annotation, AnnotationColor, AnnotationShape};
use crate::edit::{Op, encoding};
use crate::types::{Rect, ResizeSettings};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn write(
    path: &Path,
    image: &DynamicImage,
    encoding: Encoding,
    profile: Option<&[u8]>,
) -> TestResult {
    std::fs::write(path, encode(image, encoding, profile)?)?;
    Ok(())
}

/// Applies `edits` to the file at `source` and writes the result with the encoding a save uses.
fn edited(source: &Path, output: &Path, format: RasterFormat, edits: &[Op]) -> TestResult {
    let Loaded { mut image, profile } = load(source, format)?;
    for edit in edits {
        image = edit.apply(image, format)?;
    }
    write(output, &image, encoding(format, edits), profile.as_deref())
}

#[test]
fn crops_png_pixels_and_preserves_alpha() -> TestResult {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source.png");
    let output = directory.path().join("output.png");
    let mut image = RgbaImage::from_pixel(5, 4, Rgba([0, 0, 0, 0]));
    let pixel = Rgba([120, 45, 28, 140]);
    image.put_pixel(2, 1, pixel);
    write(
        &source,
        &DynamicImage::ImageRgba8(image),
        Encoding::Png(CompressionType::Fast),
        None,
    )?;
    let rect = Rect {
        x: 2,
        y: 1,
        width: 2,
        height: 2,
    };
    edited(&source, &output, RasterFormat::Png, &[Op::Crop { rect }])?;
    let cropped = load(&output, RasterFormat::Png)?.image.into_rgba8();
    assert_eq!(cropped.dimensions(), (2, 2));
    assert_eq!(cropped.get_pixel_checked(0, 0), Some(&pixel));
    assert_eq!(cropped.get_pixel_checked(0, 1), Some(&Rgba([0, 0, 0, 0])));
    let outside = Op::Crop {
        rect: Rect {
            x: u32::MAX,
            ..rect
        },
    };
    let image = load(&source, RasterFormat::Png)?.image;
    assert!(matches!(
        outside.apply(image, RasterFormat::Png),
        Err(EditError::Selection)
    ));
    Ok(())
}

#[test]
fn jpeg_pixels_and_crops_follow_the_exif_orientation() -> TestResult {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source.jpg");
    let output = directory.path().join("output.jpg");

    // TIFF IFD with a single orientation tag (6 = rotate 90 degrees clockwise).
    let exif = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 100);
    encoder.set_exif_metadata(exif.to_vec())?;
    let original = RgbImage::from_fn(24, 16, |_, y| {
        if y >= 8 {
            Rgb([255, 255, 255])
        } else {
            Rgb([0, 0, 0])
        }
    });
    encoder.encode_image(&original)?;
    std::fs::File::create(&source)?.write_all(&bytes)?;

    let upright = load(&source, RasterFormat::Jpeg)?.image;
    assert_eq!(
        dimensions(&upright),
        ImageSize {
            width: 16,
            height: 24
        }
    );
    let pixels = upright.to_luma8();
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

    let rect = Rect {
        x: 0,
        y: 0,
        width: 6,
        height: 10,
    };
    edited(&source, &output, RasterFormat::Jpeg, &[Op::Crop { rect }])?;
    let cropped = load(&output, RasterFormat::Jpeg)?.image.into_luma8();
    assert_eq!(cropped.dimensions(), (6, 10));
    assert!(cropped.pixels().all(|pixel| pixel.0 == [255]));
    Ok(())
}

#[test]
fn png_resize_does_not_bleed_color_from_transparent_pixels() -> TestResult {
    let image = RgbaImage::from_fn(20, 10, |x, _| {
        if x % 2 == 0 {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 0, 255, 0])
        }
    });
    let half = Op::Resize {
        settings: ResizeSettings {
            scale_percent: 50,
            jpeg_quality: None,
        },
    };
    let resized = half
        .apply(DynamicImage::ImageRgba8(image), RasterFormat::Png)?
        .into_rgba8();
    assert_eq!(resized.dimensions(), (10, 5));
    assert!(resized.pixels().all(|pixel| {
        let [red, green, blue, alpha] = pixel.0;
        red == 255 && green == 0 && blue == 0 && (1..255).contains(&alpha)
    }));
    Ok(())
}

#[test]
fn jpeg_quality_changes_the_saved_file_size() -> TestResult {
    let image = DynamicImage::ImageRgb8(RgbImage::from_fn(300, 240, |x, y| {
        let [red, green, blue, _] = (x ^ (y * 17)).to_le_bytes();
        Rgb([red, green, blue])
    }));
    let sizes: Vec<usize> = [95, 30]
        .into_iter()
        .map(|quality| {
            let edits = [Op::Resize {
                settings: ResizeSettings {
                    scale_percent: 60,
                    jpeg_quality: Some(quality),
                },
            }];
            let resized = edits[0].apply(image.clone(), RasterFormat::Jpeg)?;
            assert_eq!((resized.width(), resized.height()), (180, 144));
            Ok(encode(&resized, encoding(RasterFormat::Jpeg, &edits), None)?.len())
        })
        .collect::<Result<_, EditError>>()?;
    assert!(sizes.get(1) < sizes.first());
    Ok(())
}

#[test]
fn annotations_draw_every_shape_and_keep_unmarked_16_bit_pixels() -> TestResult {
    let original = Rgba([123_u16, 456, 789, 900]);
    let mut image = DynamicImage::ImageRgba16(image::ImageBuffer::from_pixel(100, 100, original));
    for (shape, color, start, end) in [
        (
            AnnotationShape::Rectangle,
            AnnotationColor::Blue,
            [10, 10],
            [30, 30],
        ),
        (
            AnnotationShape::Circle,
            AnnotationColor::Yellow,
            [40, 40],
            [60, 60],
        ),
        (
            AnnotationShape::Arrow,
            AnnotationColor::Red,
            [70, 40],
            [90, 40],
        ),
    ] {
        let mark = Annotation {
            shape,
            color,
            start,
            end,
        };
        image = Op::Annotate { mark }.apply(image, RasterFormat::Png)?;
    }
    let image = image.into_rgba16();
    assert_eq!(image.dimensions(), (100, 100));
    assert_eq!(image.get_pixel_checked(0, 0), Some(&original));
    assert_eq!(image.get_pixel_checked(20, 20), Some(&original));
    for (x, y, color) in [
        (20, 10, AnnotationColor::Blue),
        (50, 40, AnnotationColor::Yellow),
        (80, 40, AnnotationColor::Red),
    ] {
        let rgb = color.rgb().map(|channel| u16::from(channel) * 257);
        let [red, green, blue] = rgb;
        assert_eq!(
            image.get_pixel_checked(x, y),
            Some(&Rgba([red, green, blue, u16::MAX]))
        );
    }
    Ok(())
}

/// A minimal ICC profile: a 128-byte header with the size and color space signature filled in,
/// followed by a recognizable payload.
pub(crate) fn icc_profile(space: [u8; 4]) -> Vec<u8> {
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

fn every_edit(format: RasterFormat) -> Vec<Op> {
    vec![
        Op::Crop {
            rect: Rect {
                x: 4,
                y: 4,
                width: 20,
                height: 16,
            },
        },
        Op::Rotate {
            turn: crate::edit::Turn::Left,
        },
        Op::Flip {
            axis: crate::edit::Axis::Vertical,
        },
        Op::Resize {
            settings: ResizeSettings {
                scale_percent: 50,
                jpeg_quality: (format == RasterFormat::Jpeg).then_some(80),
            },
        },
        Op::Annotate {
            mark: Annotation {
                shape: AnnotationShape::Rectangle,
                color: AnnotationColor::Red,
                start: [1, 1],
                end: [6, 8],
            },
        },
    ]
}

#[test]
fn every_edit_keeps_the_color_profile() -> TestResult {
    let directory = tempfile::tempdir()?;
    let profile = icc_profile(*b"RGB ");
    let image = RgbImage::from_fn(40, 32, |x, y| {
        let [red, green, ..] = (x * 6 + y).to_le_bytes();
        Rgb([red, green, 90])
    });
    for (format, encoding) in [
        (RasterFormat::Png, Encoding::Png(CompressionType::Fast)),
        (RasterFormat::Jpeg, Encoding::Jpeg(95)),
    ] {
        let source = directory
            .path()
            .join(format!("source.{}", format.extension()));
        let output = directory
            .path()
            .join(format!("output.{}", format.extension()));
        write(
            &source,
            &DynamicImage::ImageRgb8(image.clone()),
            encoding,
            Some(&profile),
        )?;
        assert_eq!(load(&source, format)?.profile.as_ref(), Some(&profile));
        for edit in every_edit(format) {
            edited(&source, &output, format, &[edit])?;
            assert_eq!(load(&output, format)?.profile.as_ref(), Some(&profile));
        }
    }
    Ok(())
}

#[test]
fn edits_without_a_profile_write_none_and_mismatched_profiles_are_dropped() -> TestResult {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source.jpg");
    let output = directory.path().join("output.jpg");
    let gray = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(40, 32, image::Luma([80])));
    write(&source, &gray, Encoding::Jpeg(95), None)?;
    for edit in every_edit(RasterFormat::Jpeg) {
        edited(&source, &output, RasterFormat::Jpeg, &[edit])?;
        assert_eq!(load(&output, RasterFormat::Jpeg)?.profile, None);
    }

    // A gray profile stays on gray copies but not on annotated (color) ones.
    let profile = icc_profile(*b"GRAY");
    let source = directory.path().join("source.png");
    let output = directory.path().join("output.png");
    write(
        &source,
        &gray,
        Encoding::Png(CompressionType::Fast),
        Some(&profile),
    )?;
    let edits = every_edit(RasterFormat::Png);
    let (annotate, others) = edits.split_last().ok_or("edits")?;
    for edit in others {
        edited(&source, &output, RasterFormat::Png, &[*edit])?;
        assert_eq!(
            load(&output, RasterFormat::Png)?.profile.as_ref(),
            Some(&profile)
        );
    }
    edited(&source, &output, RasterFormat::Png, &[*annotate])?;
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

#[test]
fn animated_and_oversized_files_are_refused() -> TestResult {
    let directory = tempfile::tempdir()?;
    let wide = directory.path().join("wide.png");
    // A PNG header that claims 50 000 × 1 000 pixels (more than 40 megapixels).
    let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    header.extend_from_slice(&50_000_u32.to_be_bytes());
    header.extend_from_slice(&1_000_u32.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(&wide, header)?;
    assert!(load(&wide, RasterFormat::Png).is_err());
    Ok(())
}
