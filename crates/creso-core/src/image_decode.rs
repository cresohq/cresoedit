//! Decoding of raster images, in one place.
//!
//! The decoders of `image` are generic over what they read from, and every crate that names a new
//! reader gets a copy of all of them, about 300 KiB each. Decode through this module instead.

use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read, Result, Seek, SeekFrom};
use std::path::Path;

use image::{DynamicImage, ImageError, ImageFormat, ImageReader, Limits};

/// The only reader the decoders are compiled for.
enum Source<'a> {
    Bytes(Cursor<&'a [u8]>),
    File(BufReader<File>),
}

impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        match self {
            Self::Bytes(bytes) => bytes.read(buf),
            Self::File(file) => file.read(buf),
        }
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<()> {
        match self {
            Self::Bytes(bytes) => bytes.read_exact(buf),
            Self::File(file) => file.read_exact(buf),
        }
    }

    fn read_to_end(&mut self, buf: &mut Vec<u8>) -> Result<usize> {
        match self {
            Self::Bytes(bytes) => bytes.read_to_end(buf),
            Self::File(file) => file.read_to_end(buf),
        }
    }
}

impl BufRead for Source<'_> {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        match self {
            Self::Bytes(bytes) => bytes.fill_buf(),
            Self::File(file) => file.fill_buf(),
        }
    }

    fn consume(&mut self, amount: usize) {
        match self {
            Self::Bytes(bytes) => bytes.consume(amount),
            Self::File(file) => file.consume(amount),
        }
    }
}

impl Seek for Source<'_> {
    fn seek(&mut self, position: SeekFrom) -> Result<u64> {
        match self {
            Self::Bytes(bytes) => bytes.seek(position),
            Self::File(file) => file.seek(position),
        }
    }

    // Seeking to find out the position would empty the buffer of a file.
    fn stream_position(&mut self) -> Result<u64> {
        match self {
            Self::Bytes(bytes) => bytes.stream_position(),
            Self::File(file) => file.stream_position(),
        }
    }
}

/// Decodes an image of any supported format, which is detected from its first bytes.
///
/// # Errors
///
/// Returns an error for damaged or unsupported images, and for those over `limits`.
pub fn decode_image(
    bytes: &[u8],
    limits: Limits,
) -> std::result::Result<(DynamicImage, Option<ImageFormat>), ImageError> {
    let mut reader = ImageReader::new(Source::Bytes(Cursor::new(bytes))).with_guessed_format()?;
    reader.limits(limits);
    let format = reader.format();
    Ok((reader.decode()?, format))
}

/// Width and height from the header of an image file, without decoding its pixels.
pub(crate) fn read_dimensions(path: &Path) -> std::result::Result<(u32, u32), ImageError> {
    let file = BufReader::new(File::open(path)?);
    ImageReader::new(Source::File(file))
        .with_guessed_format()?
        .into_dimensions()
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use image::{Rgba, RgbaImage};
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn decodes_every_format_from_bytes_and_reads_its_size_from_a_file()
    -> std::result::Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let picture = DynamicImage::from(RgbaImage::from_pixel(5, 3, Rgba([200, 10, 30, 255])));
        for format in [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::Gif,
            ImageFormat::WebP,
            ImageFormat::Bmp,
            ImageFormat::Tiff,
        ] {
            let mut encoded = Cursor::new(Vec::new());
            let writable = match format {
                ImageFormat::Jpeg => DynamicImage::from(picture.to_rgb8()),
                _ => picture.clone(),
            };
            writable.write_to(&mut encoded, format)?;
            let bytes = encoded.into_inner();

            let (decoded, found) = decode_image(&bytes, Limits::default())?;
            assert_eq!(found, Some(format));
            assert_eq!((decoded.width(), decoded.height()), (5, 3), "{format:?}");

            let path = dir.path().join("picture");
            std::fs::write(&path, &bytes)?;
            assert_eq!(read_dimensions(&path)?, (5, 3), "{format:?}");
        }
        Ok(())
    }

    #[test]
    fn refuses_images_over_the_limits_and_damaged_ones() -> std::result::Result<(), Box<dyn Error>>
    {
        let mut encoded = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(20, 4).write_to(&mut encoded, ImageFormat::Png)?;
        let bytes = encoded.into_inner();
        let mut limits = Limits::default();
        limits.max_image_width = Some(19);
        assert!(matches!(
            decode_image(&bytes, limits),
            Err(ImageError::Limits(_))
        ));
        assert!(decode_image(b"no image", Limits::default()).is_err());
        Ok(())
    }
}
