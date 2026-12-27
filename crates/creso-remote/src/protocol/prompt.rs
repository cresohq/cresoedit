//! Sending a prompt with optional images from the Remote Companion (`POST .../prompt`).

use creso_agents::{AttachedImage, MAX_CLIPBOARD_IMAGE_BYTES};
use serde::{Deserialize, Serialize};

/// Most images one prompt may carry.
pub(crate) const MAX_PROMPT_IMAGES: usize = 6;
/// Most image bytes (decoded) one prompt may carry in total.
pub(crate) const MAX_PROMPT_IMAGE_TOTAL_BYTES: usize = 24 * 1024 * 1024;
/// Body limit of the prompt route only: Base64 grows the images by a third, and the text and
/// JSON keep the 2 MiB every other route allows.
pub(crate) const PROMPT_BODY_LIMIT: usize = MAX_PROMPT_IMAGE_TOTAL_BYTES / 3 * 4 + 2 * 1024 * 1024;

/// Request payload for `POST /api/v1/workspaces/{ws}/chats/{chat}/prompt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendPromptRequest {
    /// Prompt text, possibly empty when images are attached.
    #[serde(default)]
    pub prompt: String,
    /// Images as `{ mime_type, data }` with standard Base64 `data` (no data URL prefix).
    /// Older clients omit the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AttachedImage>,
    /// Random ID the companion picks per message and repeats when it sends the same message
    /// again after a lost answer, so the host takes the message only once. Older clients omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

impl SendPromptRequest {
    /// Checks the text and the image count and sizes without decoding the images.
    ///
    /// # Errors
    ///
    /// Returns why the host would reject the request before reading any image.
    pub fn check_limits(&self) -> Result<(), SendPromptError> {
        if self.prompt.trim().is_empty() && self.images.is_empty() {
            return Err(SendPromptError::Empty);
        }
        if self.images.len() > MAX_PROMPT_IMAGES {
            return Err(SendPromptError::TooManyImages);
        }
        let mut total = 0_usize;
        for image in &self.images {
            let len = image.bytes().len();
            if len > MAX_CLIPBOARD_IMAGE_BYTES {
                return Err(SendPromptError::ImageTooLarge);
            }
            total = total.saturating_add(len);
        }
        if total > MAX_PROMPT_IMAGE_TOTAL_BYTES {
            return Err(SendPromptError::ImagesTooLarge);
        }
        Ok(())
    }
}

/// Decodes every uploaded image and normalizes it to PNG or JPEG.
///
/// Decoding is CPU-heavy: call it on a blocking worker, never on the UI thread.
///
/// # Errors
///
/// [`SendPromptError::InvalidImage`] with the 1-based position of the first unreadable image.
pub(crate) fn normalize_prompt_images(
    images: &[AttachedImage],
) -> Result<Vec<AttachedImage>, SendPromptError> {
    images
        .iter()
        .enumerate()
        .map(|(index, image)| {
            AttachedImage::from_bytes(image.bytes()).map_err(|err| {
                tracing::debug!(index, %err, "Remote prompt image rejected");
                SendPromptError::InvalidImage(index + 1)
            })
        })
        .collect()
}

/// Reasons the host rejects a prompt from the Remote Companion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendPromptError {
    /// Neither text nor images.
    Empty,
    /// More than `MAX_PROMPT_IMAGES` images.
    TooManyImages,
    /// One image is larger than 12 MiB.
    ImageTooLarge,
    /// All images together exceed `MAX_PROMPT_IMAGE_TOTAL_BYTES`.
    ImagesTooLarge,
    /// The image at this 1-based position could not be read.
    InvalidImage(usize),
    /// The chat's agent does not accept images.
    ImagesUnsupported,
    /// The chat is gone or archived.
    Missing,
    /// The host could not send or queue the prompt.
    Failed(String),
}

impl SendPromptError {
    /// Message shown on the phone.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Empty => String::from("Add a message or an image before sending."),
            Self::TooManyImages => {
                format!("Attach at most {MAX_PROMPT_IMAGES} images to one message.")
            }
            Self::ImageTooLarge => String::from("Images must be 12 MiB or smaller."),
            Self::ImagesTooLarge => {
                String::from("These images are too large together. Send fewer at once.")
            }
            Self::InvalidImage(position) => {
                format!("Image {position} could not be read. Use a PNG or JPEG image.")
            }
            Self::ImagesUnsupported => String::from("This agent does not accept images."),
            Self::Missing => String::from("This chat is no longer open."),
            Self::Failed(reason) => reason.clone(),
        }
    }
}

/// A pending HTTP response for a prompt with images, carried with the desktop command.
#[derive(Debug, Clone)]
pub struct SendPromptReply(async_channel::Sender<Result<(), SendPromptError>>);

impl SendPromptReply {
    /// A reply and the receiver of the result.
    #[must_use]
    pub fn new() -> (Self, async_channel::Receiver<Result<(), SendPromptError>>) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Returns the result to the waiting client, if still connected.
    pub fn respond(self, result: Result<(), SendPromptError>) {
        if !self.0.is_closed() {
            let _ = self.0.try_send(result);
        }
    }
}

impl PartialEq for SendPromptReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for SendPromptReply {}

#[cfg(test)]
mod tests;
