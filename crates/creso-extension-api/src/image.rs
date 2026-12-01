//! Versioned protocol for native raster-image actions.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod annotation;
pub use annotation::{
    Annotation, AnnotationColor, AnnotationShape, MAX_ANNOTATIONS, annotation_width,
};

/// Version required in an image add-on manifest.
pub const VERSION: u32 = 3;

/// Input shown by the host for an image command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageMode {
    /// Let the user select a rectangle in the preview.
    #[default]
    Selection,
    /// Let the user adjust scale and JPEG quality.
    Resize,
    /// Let the user draw colored shapes on the image.
    #[serde(skip)]
    Annotate,
}

/// Raster formats supported by the image action protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RasterFormat {
    /// Portable Network Graphics.
    Png,
    /// JPEG.
    Jpeg,
}

impl RasterFormat {
    /// Determines the format advertised by a file name.
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("png") {
            Some(Self::Png)
        } else if extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg") {
            Some(Self::Jpeg)
        } else {
            None
        }
    }

    /// Canonical extension for this format.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

/// Size of a raster image in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct ImageSize {
    /// Horizontal pixel count.
    pub width: u32,
    /// Vertical pixel count.
    pub height: u32,
}

/// A nonempty rectangle in the orientation shown by the prepared preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct ImageSelection {
    /// Left edge measured from the first column.
    pub x: u32,
    /// Top edge measured from the first row.
    pub y: u32,
    /// Number of selected columns.
    pub width: u32,
    /// Number of selected rows.
    pub height: u32,
}

impl ImageSelection {
    /// Whether this rectangle describes a nonempty region within the image.
    pub const fn fits(self, size: ImageSize) -> bool {
        self.width > 0
            && self.height > 0
            && self.x <= size.width
            && self.y <= size.height
            && self.width <= size.width - self.x
            && self.height <= size.height - self.y
    }
}

/// Settings for the proportional resize and compression request introduced in API 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct ResizeSettings {
    /// Output dimensions as a percentage of the oriented source, from 1 to 100.
    pub scale_percent: u8,
    /// JPEG encoding quality from 1 to 100. PNG uses lossless compression.
    pub jpeg_quality: Option<u8>,
}

impl ResizeSettings {
    /// Returns the output dimensions, rounded to the nearest pixel on each axis.
    /// Invalid sources or settings return `None`.
    pub fn output_size(self, source: ImageSize, format: RasterFormat) -> Option<ImageSize> {
        let valid_quality = match format {
            RasterFormat::Png => self.jpeg_quality.is_none(),
            RasterFormat::Jpeg => self
                .jpeg_quality
                .is_some_and(|quality| (1..=100).contains(&quality)),
        };
        if !valid_quality
            || !(1..=100).contains(&self.scale_percent)
            || source.width == 0
            || source.height == 0
        {
            return None;
        }
        let scaled = |length| {
            u32::try_from((u64::from(length) * u64::from(self.scale_percent) + 50) / 100)
                .ok()
                .map(|pixels| pixels.max(1))
        };
        Some(ImageSize {
            width: scaled(source.width)?,
            height: scaled(source.height)?,
        })
    }
}

/// Each invocation receives one request. All paths refer to temporary files owned by the host.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ImageRequest {
    /// Decode the source and write a static PNG preview in the same orientation as the transform.
    Prepare {
        /// Read-only snapshot for the duration of this editing session.
        source: PathBuf,
        /// File where the preview PNG should be written.
        preview: PathBuf,
        /// Expected encoding of the snapshot.
        format: RasterFormat,
    },
    /// Apply a manifest command and encode the result in the source format.
    Transform {
        /// Command ID from the add-on manifest.
        command: String,
        /// The snapshot used to prepare the preview.
        source: PathBuf,
        /// Temporary file where the result should be written.
        output: PathBuf,
        /// Encoding of both the snapshot and the result.
        format: RasterFormat,
        /// Selection measured in pixels of the oriented source image.
        selection: ImageSelection,
    },
    /// Proportionally resize the oriented source and encode it in the source format.
    Resize {
        /// Command ID from the add-on manifest.
        command: String,
        /// The snapshot used to prepare the preview.
        source: PathBuf,
        /// Temporary file where the result should be written.
        output: PathBuf,
        /// Encoding of both the snapshot and the result.
        format: RasterFormat,
        /// Scale and encoding quality selected in the editor.
        settings: ResizeSettings,
    },
    /// Draw vector marks on the source pixels.
    Annotate {
        /// Command ID from the add-on manifest.
        command: String,
        /// Oriented source snapshot input.
        source: PathBuf,
        /// Temporary file where the result should be written.
        output: PathBuf,
        /// Source and output encoding.
        format: RasterFormat,
        /// Shapes in drawing order.
        annotations: Vec<Annotation>,
    },
}

/// Response to a single image request.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ImageResponse {
    /// The preview is ready for selection.
    Prepared {
        /// Dimensions of the oriented source.
        size: ImageSize,
        /// Pixel dimensions of the preview PNG.
        preview_size: ImageSize,
    },
    /// The result is ready to copy to the export destination.
    Saved,
    /// A user-facing error.
    Error {
        /// Description of the failure.
        message: String,
    },
}
