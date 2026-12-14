//! One open image: the decoded original, the edit history, the current pixels, and the tool in
//! use. Everything here is plain data, so it is tested without a session.

use std::path::{Path, PathBuf};

use creso_extension_api::editors::{Canvas, Changed, Effect, Layout, Tool as Button};
use image::{DynamicImage, RgbaImage};

use crate::annotation::{Annotation, AnnotationColor, AnnotationShape};
use crate::crop::CropDrag;
use crate::edit::{History, Op};
use crate::raster::{self, EditError, Loaded, dimensions};
use crate::types::{ImageSize, RasterFormat, Rect};

/// Recovery format of the edits this version records.
pub(crate) const RECOVERY_FORMAT: &str = "image.v1";

/// What the pointer does.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Mode {
    /// Nothing: the image is only shown.
    View,
    /// Dragging the edges of the rectangle to keep.
    Crop {
        /// The rectangle to keep.
        rect: Rect,
        /// The drag in progress.
        drag: Option<CropDrag>,
    },
    /// Drawing shapes.
    Annotate {
        /// The shape that follows the pointer.
        draft: Option<Annotation>,
    },
}

/// One open image.
pub(crate) struct ImageDoc {
    pub(crate) path: PathBuf,
    pub(crate) format: RasterFormat,
    base: DynamicImage,
    pub(crate) profile: Option<Vec<u8>>,
    /// Size of the file the next save replaces or compares against, in bytes.
    pub(crate) file_bytes: u64,
    pub(crate) history: History,
    current: DynamicImage,
    /// `current` as RGBA for tiles, made on the first tile after a change.
    pixels: Option<RgbaImage>,
    pub(crate) mode: Mode,
    pub(crate) shape: AnnotationShape,
    pub(crate) color: AnnotationColor,
    /// The host keeps a recovery journal for this document.
    pub(crate) recovery: bool,
}

impl ImageDoc {
    /// Opens the PNG or JPEG file at `path`.
    pub(crate) fn open(path: &Path) -> Result<Self, EditError> {
        let format = RasterFormat::from_path(path).ok_or(EditError::Format)?;
        let file_bytes = std::fs::metadata(path)?.len();
        let Loaded { image, profile } = raster::load(path, format)?;
        Ok(Self {
            path: path.to_path_buf(),
            format,
            current: image.clone(),
            base: image,
            profile,
            file_bytes,
            history: History::new(),
            pixels: None,
            mode: Mode::View,
            shape: AnnotationShape::default(),
            color: AnnotationColor::default(),
            recovery: false,
        })
    }

    /// Reads the file again and forgets every edit.
    pub(crate) fn reload(&mut self) -> Result<(), EditError> {
        let recovery = self.recovery;
        let (shape, color) = (self.shape, self.color);
        *self = Self::open(&self.path)?;
        self.recovery = recovery;
        self.shape = shape;
        self.color = color;
        Ok(())
    }

    /// Size of the current pixels.
    pub(crate) fn size(&self) -> ImageSize {
        dimensions(&self.current)
    }

    /// The current pixels.
    pub(crate) const fn current(&self) -> &DynamicImage {
        &self.current
    }

    /// The current pixels as RGBA, for tiles.
    pub(crate) fn pixels(&mut self) -> &RgbaImage {
        self.pixels.get_or_insert_with(|| self.current.to_rgba8())
    }

    fn set_current(&mut self, image: DynamicImage) {
        self.current = image;
        self.pixels = None;
    }

    /// Applies `edit` to the current pixels and adds it to the history.
    pub(crate) fn apply(&mut self, edit: Op) -> Result<(), EditError> {
        if !edit.fits(self.size(), self.format) {
            return Err(match edit {
                Op::Resize { .. } => EditError::Resize,
                Op::Annotate { .. } => EditError::Annotation,
                _ => EditError::Selection,
            });
        }
        let image = edit.apply(self.current.clone(), self.format)?;
        if !self.history.push(edit) {
            return Err(EditError::TooManyEdits);
        }
        self.set_current(image);
        Ok(())
    }

    /// Takes back the last edit. `Ok(false)` with nothing to undo.
    pub(crate) fn undo(&mut self) -> Result<bool, EditError> {
        if !self.history.undo() {
            return Ok(false);
        }
        let mut image = self.base.clone();
        for edit in self.history.applied() {
            image = edit.apply(image, self.format)?;
        }
        self.set_current(image);
        Ok(true)
    }

    /// Applies the last undone edit again. `Ok(false)` with nothing to redo.
    pub(crate) fn redo(&mut self) -> Result<bool, EditError> {
        let Some(edit) = self.history.redo() else {
            return Ok(false);
        };
        let image = edit.apply(self.current.clone(), self.format)?;
        self.set_current(image);
        Ok(true)
    }

    /// Whether the image differs from the file on disk.
    pub(crate) fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    /// How the tab looks now.
    pub(crate) fn layout(&self) -> Layout {
        let size = self.size();
        Layout {
            recovery_format: self.recovery.then(|| RECOVERY_FORMAT.into()),
            canvas: Some(Canvas::single(size.width, size.height)),
            toolbar: self.toolbar(),
            status: Some(self.status()),
            dirty: self.is_dirty(),
            ..Layout::default()
        }
    }

    /// The status line: size, format and what the pointer does.
    pub(crate) fn status(&self) -> String {
        let size = self.size();
        let base = format!(
            "{} × {} px · {}",
            size.width,
            size.height,
            self.format.name()
        );
        match &self.mode {
            Mode::View => base,
            Mode::Crop { rect, .. } => format!(
                "{base} · Crop to {} × {} px · Drag the edges, Enter applies",
                rect.width, rect.height
            ),
            Mode::Annotate { .. } => format!("{base} · Drag to draw"),
        }
    }

    /// The toolbar buttons for the current mode.
    fn toolbar(&self) -> Vec<Button> {
        match &self.mode {
            Mode::View => vec![
                button("crop", "Crop", "Select the part of the image to keep"),
                button(
                    "annotate",
                    "Annotate",
                    "Draw arrows, rectangles and circles",
                ),
                button("rotate-left", "Rotate Left", "Turn 90° counterclockwise"),
                button("rotate-right", "Rotate Right", "Turn 90° clockwise"),
                button(
                    "flip-horizontal",
                    "Flip Horizontal",
                    "Mirror left and right",
                ),
                button("flip-vertical", "Flip Vertical", "Mirror top and bottom"),
                button(
                    "resize",
                    "Resize & Compress…",
                    "Scale the image and set the JPEG quality",
                ),
            ],
            Mode::Crop { rect, .. } => vec![
                Button {
                    toggled: true,
                    ..button("crop", "Crop", "Stop cropping")
                },
                Button {
                    disabled: *rect == Rect::full(self.size()),
                    ..button("apply-crop", "Apply Crop", "Keep the selected part (Enter)")
                },
                button("cancel", "Cancel", "Stop cropping (Escape)"),
            ],
            Mode::Annotate { .. } => {
                let mut buttons = vec![Button {
                    toggled: true,
                    ..button("annotate", "Annotate", "Stop drawing")
                }];
                buttons.extend(AnnotationShape::ALL.into_iter().map(|shape| Button {
                    toggled: shape == self.shape,
                    ..button(shape.id(), shape.label(), "Shape to draw")
                }));
                buttons.push(button(
                    "color",
                    &format!("Color: {}", self.color.label()),
                    "Choose the stroke color",
                ));
                buttons
            }
        }
    }

    /// An effect after the pixels changed: everything is drawn again, and the size, toolbar and
    /// status follow.
    pub(crate) fn changed_effect(&self) -> Effect {
        Effect {
            layout: Some(self.layout()),
            changed: Changed::All,
            canvas: Some(crate::overlays::update(self)),
            dirty: Some(self.is_dirty()),
            ..Effect::default()
        }
    }

    /// An effect after only the mode, toolbar or overlays changed: no tile is drawn again.
    pub(crate) fn mode_effect(&self) -> Effect {
        Effect {
            layout: Some(self.layout()),
            canvas: Some(crate::overlays::update(self)),
            ..Effect::default()
        }
    }
}

fn button(id: &str, label: &str, tooltip: &str) -> Button {
    Button {
        id: id.into(),
        label: label.into(),
        tooltip: Some(tooltip.into()),
        toggled: false,
        disabled: false,
        prompt: None,
    }
}

#[cfg(test)]
pub(crate) mod tests;
