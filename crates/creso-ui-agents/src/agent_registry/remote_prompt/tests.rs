use std::error::Error;
use std::path::PathBuf;

use creso_agents::{AttachedImage, ProviderId};

use super::*;

/// A valid 1×1 RGBA PNG as the phone uploads it.
fn pixel() -> Result<AttachedImage, serde_json::Error> {
    serde_json::from_value(serde_json::json!({
        "mime_type": "image/png",
        "data": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
    }))
}

fn session() -> AgentSessionState {
    AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Codex,
        None,
        None,
        "New chat".into(),
    )
}

#[test]
fn wraps_images_as_numbered_header_attachments() -> Result<(), Box<dyn Error>> {
    let attachments = image_attachments(vec![pixel()?, pixel()?]);
    let labels: Vec<&str> = attachments.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(labels, ["Image 1", "Image 2"]);
    assert!(
        attachments
            .iter()
            .all(|a| a.image.is_some() && a.inline_range.is_none() && !a.prompt_skill)
    );
    assert_eq!(image_attachments(Vec::new()), Vec::new());
    Ok(())
}

#[test]
fn rejects_images_only_for_agents_without_image_support() -> Result<(), Box<dyn Error>> {
    let mut session = session();
    let images = image_attachments(vec![pixel()?]);
    for (support, allowed) in [(None, true), (Some(true), true), (Some(false), false)] {
        session.supports_images = support;
        assert_eq!(check_images(&session, &images).is_ok(), allowed);
        assert_eq!(check_images(&session, &[]), Ok(()));
    }
    session.supports_images = Some(false);
    assert_eq!(
        check_images(&session, &images),
        Err(SendPromptError::ImagesUnsupported)
    );
    Ok(())
}

#[test]
fn queues_image_only_prompts_with_their_images() -> Result<(), Box<dyn Error>> {
    let mut session = session();
    session.full_auto = true;
    queue_remote_prompt(
        &mut session,
        String::new(),
        image_attachments(vec![pixel()?]),
    );
    let queued = session
        .prompt_queue
        .iter()
        .next()
        .ok_or("prompt was not queued")?;
    assert_eq!(queued.text, "");
    assert_eq!(queued.attachments.len(), 1);
    assert_eq!(session.automatic_prompt, Some(queued.id));
    Ok(())
}
