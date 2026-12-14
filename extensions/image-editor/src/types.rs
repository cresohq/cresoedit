//! Formats, sizes, rectangles and resize settings of the editor, in pixels of the image as it is
//! shown (after its EXIF orientation).

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The raster formats the editor opens and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RasterFormat {
    /// Portable Network Graphics.
    Png,
    /// JPEG.
    Jpeg,
}

impl RasterFormat {
    /// The format a file name advertises.
    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("png") {
            Some(Self::Png)
        } else if extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg") {
            Some(Self::Jpeg)
        } else {
            None
        }
    }

    /// Canonical file extension.
    pub(crate) const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }

    /// Name in the status line.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
        }
    }
}

/// Size of an image in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct ImageSize {
    /// Columns.
    pub(crate) width: u32,
    /// Rows.
    pub(crate) height: u32,
}

/// A rectangle of an image in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct Rect {
    /// Left edge.
    pub(crate) x: u32,
    /// Top edge.
    pub(crate) y: u32,
    /// Columns.
    pub(crate) width: u32,
    /// Rows.
    pub(crate) height: u32,
}

impl Rect {
    /// The whole image.
    pub(crate) const fn full(size: ImageSize) -> Self {
        Self {
            x: 0,
            y: 0,
            width: size.width,
            height: size.height,
        }
    }

    /// Whether this is a nonempty region within an image of `size`.
    pub(crate) const fn fits(self, size: ImageSize) -> bool {
        self.width > 0
            && self.height > 0
            && self.x <= size.width
            && self.y <= size.height
            && self.width <= size.width - self.x
            && self.height <= size.height - self.y
    }
}

/// Proportional resize and compression settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct ResizeSettings {
    /// Output size as a percentage of the current image, from 1 to 100.
    pub(crate) scale_percent: u8,
    /// JPEG quality from 1 to 100; `None` for PNG, which is compressed losslessly.
    pub(crate) jpeg_quality: Option<u8>,
}

impl ResizeSettings {
    /// The output size, rounded to the nearest pixel on each axis. `None` for invalid settings
    /// or an empty source.
    pub(crate) fn output_size(self, source: ImageSize, format: RasterFormat) -> Option<ImageSize> {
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

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: ImageSize = ImageSize {
        width: 200,
        height: 100,
    };

    #[test]
    fn rectangles_must_be_nonempty_and_inside() {
        assert!(Rect::full(SIZE).fits(SIZE));
        let rect = Rect {
            x: 150,
            y: 50,
            width: 50,
            height: 50,
        };
        assert!(rect.fits(SIZE));
        assert!(!Rect { width: 51, ..rect }.fits(SIZE));
        assert!(!Rect { width: 0, ..rect }.fits(SIZE));
        assert!(
            !Rect {
                x: u32::MAX,
                ..rect
            }
            .fits(SIZE)
        );
    }

    #[test]
    fn resize_rounds_and_checks_the_quality_for_the_format() {
        let half = ResizeSettings {
            scale_percent: 50,
            jpeg_quality: None,
        };
        assert_eq!(
            half.output_size(SIZE, RasterFormat::Png),
            Some(ImageSize {
                width: 100,
                height: 50
            })
        );
        assert_eq!(half.output_size(SIZE, RasterFormat::Jpeg), None);
        let jpeg = ResizeSettings {
            scale_percent: 1,
            jpeg_quality: Some(80),
        };
        let tiny = ImageSize {
            width: 3,
            height: 1,
        };
        assert_eq!(
            jpeg.output_size(tiny, RasterFormat::Jpeg),
            Some(ImageSize {
                width: 1,
                height: 1
            })
        );
        assert_eq!(jpeg.output_size(tiny, RasterFormat::Png), None);
        let zero = ResizeSettings {
            scale_percent: 0,
            jpeg_quality: None,
        };
        assert_eq!(zero.output_size(SIZE, RasterFormat::Png), None);
        let tall = ImageSize {
            width: 1,
            height: 101,
        };
        assert_eq!(
            half.output_size(tall, RasterFormat::Png),
            Some(ImageSize {
                width: 1,
                height: 51
            })
        );
    }

    #[test]
    fn formats_follow_the_file_extension() {
        assert_eq!(
            RasterFormat::from_path(Path::new("a.PNG")),
            Some(RasterFormat::Png)
        );
        assert_eq!(
            RasterFormat::from_path(Path::new("a.jpeg")),
            Some(RasterFormat::Jpeg)
        );
        assert_eq!(RasterFormat::from_path(Path::new("a.gif")), None);
    }
}
