use std::fs;

use image::codecs::png::CompressionType;
use image::{Rgb, RgbImage};

use super::*;
use crate::edit::{Axis, Turn};
use crate::raster::{Encoding, encode};
use crate::types::ResizeSettings;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A 40 × 20 color image with an RGB profile, written as `name` in `dir`.
pub(crate) fn sample(dir: &Path, name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let path = dir.join(name);
    let format = RasterFormat::from_path(&path).ok_or("format")?;
    let image = DynamicImage::ImageRgb8(RgbImage::from_fn(40, 20, |x, y| {
        let [red, green, ..] = (x * 6 + y * 3).to_le_bytes();
        Rgb([red, green, 120])
    }));
    let encoding = match format {
        RasterFormat::Png => Encoding::Png(CompressionType::Fast),
        RasterFormat::Jpeg => Encoding::Jpeg(95),
    };
    let profile = crate::raster::tests::icc_profile(*b"RGB ");
    fs::write(&path, encode(&image, encoding, Some(&profile))?)?;
    Ok(path)
}

#[test]
fn edits_undo_and_redo_recompute_the_same_pixels() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut doc = ImageDoc::open(&sample(dir.path(), "a.png")?)?;
    let original = doc.current().to_rgba8();
    doc.apply(Op::Rotate { turn: Turn::Right })?;
    doc.apply(Op::Crop {
        rect: Rect {
            x: 2,
            y: 3,
            width: 10,
            height: 12,
        },
    })?;
    assert_eq!(
        doc.size(),
        ImageSize {
            width: 10,
            height: 12
        }
    );
    let edited = doc.current().to_rgba8();
    assert!(doc.is_dirty());
    assert!(doc.undo()? && doc.undo()?);
    assert!(!doc.undo()?);
    assert_eq!(doc.current().to_rgba8(), original);
    assert!(!doc.is_dirty());
    assert!(doc.redo()? && doc.redo()?);
    assert_eq!(doc.current().to_rgba8(), edited);
    assert_eq!(doc.pixels().dimensions(), (10, 12));
    // An edit that does not fit is refused and leaves the history alone.
    assert!(
        doc.apply(Op::Crop {
            rect: Rect::full(doc.size())
        })
        .is_err()
    );
    assert_eq!(doc.history.applied().len(), 2);
    Ok(())
}

#[cfg(unix)]
fn mode(path: &Path) -> std::io::Result<u32> {
    use std::os::unix::fs::PermissionsExt as _;
    Ok(fs::metadata(path)?.permissions().mode() & 0o777)
}

#[test]
fn save_as_writes_a_readable_copy_with_the_profile() -> TestResult {
    let dir = tempfile::tempdir()?;
    let source = sample(dir.path(), "photo.jpg")?;
    let mut doc = ImageDoc::open(&source)?;
    doc.apply(Op::Flip {
        axis: Axis::Horizontal,
    })?;
    let copy = dir.path().join("photo-edited.jpg");
    let effect = doc.save(copy.to_str())?;
    assert_eq!(effect.dirty, Some(false));
    assert!(!doc.is_dirty());
    assert_eq!(doc.path, copy, "the document belongs to the copy now");
    let saved = raster::load(&copy, RasterFormat::Jpeg)?;
    assert_eq!(
        saved.profile,
        Some(crate::raster::tests::icc_profile(*b"RGB "))
    );
    #[cfg(unix)]
    {
        let ordinary = dir.path().join("ordinary");
        fs::write(&ordinary, b"x")?;
        assert_eq!(mode(&copy)?, mode(&ordinary)?);
    }
    // The format stays: a PNG name is refused.
    let png = dir.path().join("photo.png");
    assert!(matches!(
        doc.save(png.to_str()),
        Err(EditError::TargetFormat("jpg"))
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn saving_in_place_keeps_the_permissions() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir()?;
    let source = sample(dir.path(), "a.png")?;
    fs::set_permissions(&source, fs::Permissions::from_mode(0o640))?;
    let mut doc = ImageDoc::open(&source)?;
    doc.apply(Op::Rotate { turn: Turn::Left })?;
    doc.save(None)?;
    assert_eq!(mode(&source)?, 0o640);
    let saved = raster::load(&source, RasterFormat::Png)?.image;
    assert_eq!((saved.width(), saved.height()), (20, 40));
    // Nothing to write without changes.
    assert_eq!(doc.save(None)?.dirty, Some(false));
    Ok(())
}

#[cfg(unix)]
#[test]
fn saving_through_a_link_writes_the_linked_file() -> TestResult {
    let dir = tempfile::tempdir()?;
    let source = sample(dir.path(), "a.png")?;
    let link = dir.path().join("link.png");
    std::os::unix::fs::symlink(&source, &link)?;
    let mut doc = ImageDoc::open(&link)?;
    doc.apply(Op::Rotate { turn: Turn::Left })?;
    doc.save(None)?;
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    let saved = raster::load(&source, RasterFormat::Png)?.image;
    assert_eq!((saved.width(), saved.height()), (20, 40));
    Ok(())
}

#[test]
fn recompressing_must_make_the_file_smaller() -> TestResult {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("flat.png");
    let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(120, 80, Rgb([40, 20, 200])));
    fs::write(
        &source,
        encode(&image, Encoding::Png(CompressionType::Uncompressed), None)?,
    )?;
    let full_size = Op::Resize {
        settings: ResizeSettings {
            scale_percent: 100,
            jpeg_quality: None,
        },
    };
    let mut doc = ImageDoc::open(&source)?;
    doc.apply(full_size)?;
    let effect = doc.save(None)?;
    assert!(effect.message.is_some_and(|text| text.contains('→')));
    assert_eq!(
        raster::load(&source, RasterFormat::Png)?.image.to_rgb8(),
        image.to_rgb8()
    );
    // Compressing the already compressed file again gains nothing.
    let mut again = ImageDoc::open(&source)?;
    again.apply(full_size)?;
    assert!(matches!(
        again.save(None),
        Err(EditError::AlreadyCompressed)
    ));
    Ok(())
}

#[test]
fn saving_in_place_replaces_a_file_that_is_still_open() -> TestResult {
    let dir = tempfile::tempdir()?;
    let source = sample(dir.path(), "photo.png")?;
    // The host's recovery journal keeps the original open while the image is edited.
    let journal = fs::File::open(&source)?;
    let mut doc = ImageDoc::open(&source)?;
    doc.apply(Op::Rotate { turn: Turn::Right })?;
    doc.save(None)?;
    let saved = raster::load(&source, RasterFormat::Png)?.image;
    assert_eq!((saved.width(), saved.height()), (20, 40));
    drop(journal);
    Ok(())
}

#[test]
fn reload_forgets_edits_and_keeps_the_tool_choice() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut doc = ImageDoc::open(&sample(dir.path(), "a.png")?)?;
    doc.recovery = true;
    doc.color = AnnotationColor::Black;
    doc.apply(Op::Rotate { turn: Turn::Left })?;
    doc.reload()?;
    assert!(!doc.is_dirty());
    assert_eq!(doc.size().width, 40);
    assert!(doc.recovery);
    assert_eq!(doc.color, AnnotationColor::Black);
    assert_eq!(
        doc.layout().recovery_format.as_deref(),
        Some(RECOVERY_FORMAT)
    );
    Ok(())
}

#[test]
fn files_that_are_not_png_or_jpeg_do_not_open() -> TestResult {
    let dir = tempfile::tempdir()?;
    let gif = dir.path().join("a.gif");
    fs::write(&gif, b"GIF89a")?;
    assert!(matches!(ImageDoc::open(&gif), Err(EditError::Format)));
    let broken = dir.path().join("broken.png");
    fs::write(&broken, b"not a png")?;
    assert!(ImageDoc::open(&broken).is_err());
    Ok(())
}
