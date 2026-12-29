use std::error::Error;

use creso_agents::{AttachedImage, MAX_CLIPBOARD_IMAGE_BYTES};

use super::*;

/// A valid 1×1 RGBA PNG.
const PIXEL_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/// An upload as the phone sends it; `data` is standard Base64.
fn upload(data: &str) -> Result<AttachedImage, serde_json::Error> {
    serde_json::from_value(serde_json::json!({ "mime_type": "image/png", "data": data }))
}

/// Base64 for `len` zero bytes (`len` a multiple of 3).
fn zeros(len: usize) -> String {
    "AAAA".repeat(len / 3)
}

fn request(prompt: &str, images: Vec<AttachedImage>) -> SendPromptRequest {
    SendPromptRequest {
        prompt: prompt.to_owned(),
        images,
        mentions: PromptMentions::default(),
        request_id: None,
    }
}

#[test]
fn older_clients_without_images_still_parse() -> Result<(), Box<dyn Error>> {
    let req: SendPromptRequest = serde_json::from_str(r#"{"prompt":"hi"}"#)?;
    assert_eq!(req, request("hi", Vec::new()));
    assert_eq!(serde_json::to_string(&req)?, r#"{"prompt":"hi"}"#);
    let image_only: SendPromptRequest = serde_json::from_value(serde_json::json!({
        "images": [{ "mime_type": "image/png", "data": PIXEL_PNG }]
    }))?;
    assert_eq!(image_only.prompt, "");
    assert_eq!(image_only.images.len(), 1);
    Ok(())
}

#[test]
fn accepts_text_or_images_and_rejects_neither() -> Result<(), Box<dyn Error>> {
    assert_eq!(
        request("  ", Vec::new()).check_limits(),
        Err(SendPromptError::Empty)
    );
    assert_eq!(request("text", Vec::new()).check_limits(), Ok(()));
    assert_eq!(request("", vec![upload(PIXEL_PNG)?]).check_limits(), Ok(()));
    Ok(())
}

#[test]
fn caps_image_count_and_sizes() -> Result<(), Box<dyn Error>> {
    let many = vec![upload(PIXEL_PNG)?; MAX_PROMPT_IMAGES + 1];
    assert_eq!(
        request("", many).check_limits(),
        Err(SendPromptError::TooManyImages)
    );
    let too_big = upload(&zeros(MAX_CLIPBOARD_IMAGE_BYTES + 3))?;
    assert_eq!(
        request("", vec![too_big]).check_limits(),
        Err(SendPromptError::ImageTooLarge)
    );
    let large = upload(&zeros(MAX_CLIPBOARD_IMAGE_BYTES - 2))?;
    assert_eq!(
        request("", vec![large.clone(), large.clone()]).check_limits(),
        Ok(())
    );
    assert_eq!(
        request("", vec![large; 3]).check_limits(),
        Err(SendPromptError::ImagesTooLarge)
    );
    const { assert!(PROMPT_BODY_LIMIT > MAX_PROMPT_IMAGE_TOTAL_BYTES / 3 * 4) };
    Ok(())
}

#[test]
fn normalizes_images_and_reports_the_unreadable_one() -> Result<(), Box<dyn Error>> {
    let images = normalize_prompt_images(&[upload(PIXEL_PNG)?]).map_err(|err| err.message())?;
    assert_eq!(images.len(), 1);
    assert_eq!(
        images.first().map(|i| i.mime_type.as_str()),
        Some("image/png")
    );
    for bad in ["AAAA", "not base64!"] {
        assert_eq!(
            normalize_prompt_images(&[upload(PIXEL_PNG)?, upload(bad)?]),
            Err(SendPromptError::InvalidImage(2))
        );
    }
    assert!(
        SendPromptError::InvalidImage(2)
            .message()
            .contains("Image 2")
    );
    Ok(())
}
