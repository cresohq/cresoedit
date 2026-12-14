//! Edits as values: each one turns the current pixels into new ones. The document keeps the
//! list for undo, redo and recovery and computes the pixels from the original and the list.

use image::DynamicImage;
use image::codecs::png::CompressionType;
use serde::{Deserialize, Serialize};

use crate::annotation::Annotation;
use crate::raster::{EditError, Encoding, annotate, dimensions, resize};
use crate::types::{ImageSize, RasterFormat, Rect, ResizeSettings};

/// A quarter turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Turn {
    /// Counterclockwise.
    Left,
    /// Clockwise.
    Right,
}

/// A mirror axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Axis {
    /// Left and right swap.
    Horizontal,
    /// Top and bottom swap.
    Vertical,
}

/// One edit, in pixels of the image it applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Op {
    /// Keep only `rect`.
    Crop {
        /// The region to keep.
        rect: Rect,
    },
    /// Turn by 90 degrees.
    Rotate {
        /// Which way.
        turn: Turn,
    },
    /// Mirror.
    Flip {
        /// Along which axis.
        axis: Axis,
    },
    /// Scale proportionally and set the JPEG quality of the saved file.
    Resize {
        /// Scale and quality.
        settings: ResizeSettings,
    },
    /// Draw a shape.
    Annotate {
        /// The shape.
        mark: Annotation,
    },
}

impl Op {
    /// Whether the edit can apply to an image of `size` in `format`.
    pub(crate) fn fits(self, size: ImageSize, format: RasterFormat) -> bool {
        match self {
            Self::Crop { rect } => rect.fits(size) && rect != Rect::full(size),
            Self::Rotate { .. } | Self::Flip { .. } => true,
            Self::Resize { settings } => settings.output_size(size, format).is_some(),
            Self::Annotate { mark } => mark.fits(size),
        }
    }

    /// The pixels after this edit.
    pub(crate) fn apply(
        self,
        image: DynamicImage,
        format: RasterFormat,
    ) -> Result<DynamicImage, EditError> {
        let size = dimensions(&image);
        match self {
            Self::Crop { rect } => {
                if !rect.fits(size) {
                    return Err(EditError::Selection);
                }
                Ok(image.crop_imm(rect.x, rect.y, rect.width, rect.height))
            }
            Self::Rotate { turn: Turn::Left } => Ok(image.rotate270()),
            Self::Rotate { turn: Turn::Right } => Ok(image.rotate90()),
            Self::Flip {
                axis: Axis::Horizontal,
            } => Ok(image.fliph()),
            Self::Flip {
                axis: Axis::Vertical,
            } => Ok(image.flipv()),
            Self::Resize { settings } => {
                let target = settings
                    .output_size(size, format)
                    .ok_or(EditError::Resize)?;
                Ok(if target == size {
                    image
                } else {
                    resize::resample(image, target)
                })
            }
            Self::Annotate { mark } => annotate::draw(image, mark),
        }
    }
}

/// How a file with `edits` applied is encoded: the JPEG quality of the last resize (95 for
/// annotated images and 92 otherwise, as Image Editor 1.0 did), and the strongest PNG
/// compression after a resize.
pub(crate) fn encoding(format: RasterFormat, edits: &[Op]) -> Encoding {
    let resized = edits.iter().rev().find_map(|edit| match edit {
        Op::Resize { settings } => Some(*settings),
        _ => None,
    });
    match format {
        RasterFormat::Png if resized.is_some() => Encoding::Png(CompressionType::Best),
        RasterFormat::Png => Encoding::Png(CompressionType::Fast),
        RasterFormat::Jpeg => {
            let annotated = edits.iter().any(|edit| matches!(edit, Op::Annotate { .. }));
            let fallback = if annotated { 95 } else { 92 };
            Encoding::Jpeg(
                resized
                    .and_then(|settings| settings.jpeg_quality)
                    .unwrap_or(fallback),
            )
        }
    }
}

/// Whether `edits` only recompress the file: resizes to 100 % and nothing else. Such a save
/// must make the file smaller, or it fails like Image Editor 1.0's Resize & Compress did.
pub(crate) fn only_recompresses(edits: &[Op]) -> bool {
    !edits.is_empty()
        && edits
            .iter()
            .all(|edit| matches!(edit, Op::Resize { settings } if settings.scale_percent == 100))
}

/// The edits of a document: applied ones first, then the ones undo took back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct History {
    edits: Vec<Op>,
    applied: usize,
    /// How many edits the file on disk has; `None` when no position matches it.
    saved: Option<usize>,
}

impl History {
    /// Most edits kept. Undo computes the pixels again from the original, so the list stays
    /// short enough to do that quickly.
    pub(crate) const MAX: usize = 500;

    /// A history with nothing to undo, matching the file on disk.
    pub(crate) const fn new() -> Self {
        Self {
            edits: Vec::new(),
            applied: 0,
            saved: Some(0),
        }
    }

    /// The edits that are applied, oldest first.
    pub(crate) fn applied(&self) -> &[Op] {
        self.edits.get(..self.applied).unwrap_or_default()
    }

    /// Adds `edit` after the applied ones and forgets what was undone.
    pub(crate) fn push(&mut self, edit: Op) -> bool {
        if self.applied >= Self::MAX {
            return false;
        }
        self.edits.truncate(self.applied);
        if self.saved.is_some_and(|saved| saved > self.applied) {
            self.saved = None;
        }
        self.edits.push(edit);
        self.applied += 1;
        true
    }

    /// Takes back the last edit. `false` with nothing to undo.
    pub(crate) const fn undo(&mut self) -> bool {
        if self.applied == 0 {
            return false;
        }
        self.applied -= 1;
        true
    }

    /// Applies the next undone edit again and returns it.
    pub(crate) fn redo(&mut self) -> Option<Op> {
        let edit = *self.edits.get(self.applied)?;
        self.applied += 1;
        Some(edit)
    }

    /// The current position matches the file on disk.
    pub(crate) const fn mark_saved(&mut self) {
        self.saved = Some(self.applied);
    }

    /// No position matches the file on disk any more.
    pub(crate) const fn forget_saved(&mut self) {
        self.saved = None;
    }

    /// Whether the edits differ from the file on disk.
    pub(crate) fn is_dirty(&self) -> bool {
        self.saved != Some(self.applied)
    }
}

#[cfg(test)]
mod tests;
