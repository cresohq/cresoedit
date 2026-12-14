use image::{DynamicImage, Rgba, RgbaImage};

use super::*;
use crate::annotation::{AnnotationColor, AnnotationShape};

/// A 3 × 2 image whose pixels are numbered left to right, top to bottom.
fn numbered() -> DynamicImage {
    DynamicImage::ImageRgba8(RgbaImage::from_fn(3, 2, |x, y| {
        let index = u8::try_from(y * 3 + x).unwrap_or(0);
        Rgba([index, 0, 0, 255])
    }))
}

fn reds(image: &DynamicImage) -> Vec<u8> {
    image.to_rgba8().pixels().map(|pixel| pixel.0[0]).collect()
}

#[test]
fn rotations_and_flips_move_pixels() -> Result<(), EditError> {
    let png = RasterFormat::Png;
    let right = Op::Rotate { turn: Turn::Right }.apply(numbered(), png)?;
    assert_eq!((right.width(), right.height()), (2, 3));
    assert_eq!(reds(&right), [3, 0, 4, 1, 5, 2]);
    let left = Op::Rotate { turn: Turn::Left }.apply(numbered(), png)?;
    assert_eq!(reds(&left), [2, 5, 1, 4, 0, 3]);
    let mirrored = Op::Flip {
        axis: Axis::Horizontal,
    }
    .apply(numbered(), png)?;
    assert_eq!(reds(&mirrored), [2, 1, 0, 5, 4, 3]);
    let upside_down = Op::Flip {
        axis: Axis::Vertical,
    }
    .apply(numbered(), png)?;
    assert_eq!(reds(&upside_down), [3, 4, 5, 0, 1, 2]);
    Ok(())
}

#[test]
fn edits_check_their_target() {
    let size = ImageSize {
        width: 10,
        height: 10,
    };
    let full = Op::Crop {
        rect: Rect::full(size),
    };
    assert!(
        !full.fits(size, RasterFormat::Png),
        "cropping to everything is no edit"
    );
    let png_quality = Op::Resize {
        settings: ResizeSettings {
            scale_percent: 50,
            jpeg_quality: Some(80),
        },
    };
    assert!(!png_quality.fits(size, RasterFormat::Png));
    assert!(png_quality.fits(size, RasterFormat::Jpeg));
    let mark = Op::Annotate {
        mark: Annotation {
            shape: AnnotationShape::Arrow,
            color: AnnotationColor::Red,
            start: [0, 0],
            end: [11, 0],
        },
    };
    assert!(!mark.fits(size, RasterFormat::Png));
}

#[test]
fn encoding_follows_the_last_resize_and_annotations() {
    let resize = |quality| Op::Resize {
        settings: ResizeSettings {
            scale_percent: 100,
            jpeg_quality: quality,
        },
    };
    let mark = Op::Annotate {
        mark: Annotation {
            shape: AnnotationShape::Arrow,
            color: AnnotationColor::Red,
            start: [0, 0],
            end: [1, 0],
        },
    };
    let jpeg = RasterFormat::Jpeg;
    assert_eq!(encoding(jpeg, &[]), Encoding::Jpeg(92));
    assert_eq!(encoding(jpeg, &[mark]), Encoding::Jpeg(95));
    assert_eq!(
        encoding(jpeg, &[resize(Some(40)), mark, resize(Some(70))]),
        Encoding::Jpeg(70)
    );
    assert_eq!(
        encoding(RasterFormat::Png, &[]),
        Encoding::Png(CompressionType::Fast)
    );
    assert_eq!(
        encoding(RasterFormat::Png, &[resize(None)]),
        Encoding::Png(CompressionType::Best)
    );
    assert!(only_recompresses(&[resize(None), resize(None)]));
    assert!(!only_recompresses(&[]));
    assert!(!only_recompresses(&[resize(None), mark]));
}

#[test]
fn history_undoes_redoes_and_tracks_the_saved_position() {
    let flip = Op::Flip {
        axis: Axis::Horizontal,
    };
    let turn = Op::Rotate { turn: Turn::Left };
    let mut history = History::new();
    assert!(!history.is_dirty());
    assert!(history.push(flip));
    assert!(history.is_dirty());
    history.mark_saved();
    assert!(history.push(turn));
    assert!(history.undo());
    assert!(!history.is_dirty(), "back at the saved position");
    assert_eq!(history.redo(), Some(turn));
    assert_eq!(history.redo(), None);
    assert!(history.undo() && history.undo());
    assert!(!history.undo());
    assert!(history.is_dirty());
    // A new edit after undoing past the save drops the redo steps and the saved position.
    assert!(history.push(turn));
    assert_eq!(history.applied(), [turn]);
    assert!(history.undo());
    assert!(history.is_dirty());
    history.forget_saved();
    assert!(history.is_dirty());
}

#[test]
fn history_has_a_limit() {
    let mut history = History::new();
    let flip = Op::Flip {
        axis: Axis::Vertical,
    };
    for _ in 0..History::MAX {
        assert!(history.push(flip));
    }
    assert!(!history.push(flip));
    assert!(history.undo());
    assert!(history.push(flip));
}
