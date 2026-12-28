//! Clipboard images are stored with their chat and shared across in-memory snapshots.

use std::io::Cursor;
use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::AgentError;

/// Maximum compressed size of a single clipboard image.
pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 12 * 1024 * 1024;

/// A clipboard image encoded for use in agent prompt protocols.
#[derive(Debug, Clone)]
pub struct AttachedImage {
    /// Media type of the encoded image.
    pub mime_type: String,
    /// Standard Base64 without a data URL prefix.
    pub data: Arc<str>,
    /// Decoded image bytes kept for UI previews (not serialized).
    bytes: Arc<[u8]>,
}

impl PartialEq for AttachedImage {
    fn eq(&self, other: &Self) -> bool {
        self.mime_type == other.mime_type && self.data == other.data
    }
}

impl Eq for AttachedImage {}

impl Serialize for AttachedImage {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        #[derive(Serialize)]
        struct Wire<'a> {
            mime_type: &'a str,
            data: &'a str,
        }
        Wire {
            mime_type: &self.mime_type,
            data: &self.data,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AttachedImage {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Wire {
            mime_type: String,
            data: Arc<str>,
        }
        let wire = Wire::deserialize(deserializer)?;
        let bytes = STANDARD
            .decode(wire.data.as_ref())
            .inspect_err(|err| tracing::warn!(%err, "A saved image attachment is damaged"))
            .map_or_else(|_| Arc::from([]), Arc::<[u8]>::from);
        Ok(Self {
            mime_type: wire.mime_type,
            data: wire.data,
            bytes,
        })
    }
}

impl AttachedImage {
    /// Validates a clipboard image and normalizes it to PNG or JPEG.
    ///
    /// # Errors
    ///
    /// Returns an error for unreadable, unsupported, or oversized images.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, AgentError> {
        check_size(bytes)?;
        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(AgentError::from)?;
        let format = reader.format();
        let mut limits = Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(160 * 1024 * 1024);
        reader.limits(limits);
        let decoded = reader.decode().map_err(|err| image_error(&err))?;
        let (mime_type, encoded, raw) = match format {
            Some(ImageFormat::Png) => (
                "image/png",
                STANDARD.encode(bytes),
                Arc::<[u8]>::from(bytes.to_vec()),
            ),
            Some(ImageFormat::Jpeg) => (
                "image/jpeg",
                STANDARD.encode(bytes),
                Arc::<[u8]>::from(bytes.to_vec()),
            ),
            _ => {
                let mut png = Cursor::new(Vec::new());
                decoded
                    .write_to(&mut png, ImageFormat::Png)
                    .map_err(|err| image_error(&err))?;
                let raw = png.into_inner();
                check_size(&raw)?;
                let encoded = STANDARD.encode(&raw);
                ("image/png", encoded, Arc::<[u8]>::from(raw))
            }
        };
        Ok(Self {
            mime_type: mime_type.to_owned(),
            data: encoded.into(),
            bytes: raw,
        })
    }

    /// Returns the decoded image bytes used for UI previews.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

fn check_size(bytes: &[u8]) -> Result<(), AgentError> {
    if bytes.len() <= MAX_CLIPBOARD_IMAGE_BYTES {
        Ok(())
    } else {
        Err(AgentError::Protocol(
            "Clipboard images must be 12 MiB or smaller.".into(),
        ))
    }
}

fn image_error(err: &image::ImageError) -> AgentError {
    AgentError::Protocol(format!("Could not read clipboard image: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_tiff_and_retains_png_for_storage() -> Result<(), Box<dyn std::error::Error>> {
        let image = image::DynamicImage::new_rgb8(2, 2);
        let mut tiff = Cursor::new(Vec::new());
        image.write_to(&mut tiff, ImageFormat::Tiff)?;
        let attachment = AttachedImage::from_bytes(tiff.get_ref())?;
        assert_eq!(attachment.mime_type, "image/png");
        let png = STANDARD.decode(&*attachment.data)?;
        assert_eq!(image::guess_format(&png)?, ImageFormat::Png);
        assert_eq!(attachment.bytes(), png.as_slice());
        assert_eq!(AttachedImage::from_bytes(&png)?, attachment);
        let roundtrip: AttachedImage = serde_json::from_str(&serde_json::to_string(&attachment)?)?;
        assert_eq!(roundtrip, attachment);
        assert_eq!(roundtrip.bytes(), attachment.bytes());
        assert!(AttachedImage::from_bytes(b"not image data").is_err());
        Ok(())
    }

    #[test]
    fn a_damaged_image_still_loads_and_is_saved_unchanged() -> Result<(), serde_json::Error> {
        let saved = r#"{"mime_type":"image/png","data":"iVBOR*damaged"}"#;
        let image: AttachedImage = serde_json::from_str(saved)?;
        assert_eq!(image.bytes(), [] as [u8; 0]);
        assert_eq!(serde_json::to_string(&image)?, saved);
        Ok(())
    }
}
