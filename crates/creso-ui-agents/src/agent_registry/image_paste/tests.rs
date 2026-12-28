use std::error::Error;
use std::path::Path;

use creso_agents::{AgentError, AttachedImage, ProviderId};
use creso_kit::{App, BorrowAppContext};

use super::*;

/// A valid 1×1 RGBA PNG.
fn pixel() -> Result<AttachedImage, serde_json::Error> {
    serde_json::from_value(serde_json::json!({
        "mime_type": "image/png",
        "data": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
    }))
}

fn session(local_id: LocalSessionId, chat_id: &str, cwd: &Path) -> AgentSessionState {
    AgentSessionState::new(
        local_id,
        chat_id.to_owned(),
        cwd.to_path_buf(),
        ProviderId::Codex,
        None,
        None,
        String::from("New chat"),
    )
}

fn add_chat(cwd: &Path, local_id: LocalSessionId, chat_id: &str, cx: &mut App) {
    let canonical = normalize_workspace_path(cwd);
    cx.update_global::<AgentRegistry, _>(|reg, _| {
        reg.ensure_workspace_mut(&canonical, true)
            .sessions
            .push(session(local_id, chat_id, cwd));
    });
}

fn chat<'a>(cwd: &Path, chat_id: &str, cx: &'a App) -> Option<&'a AgentSessionState> {
    cx.global::<AgentRegistry>()
        .workspace(cwd)?
        .session_by_chat_id(chat_id)
}

#[test]
fn finishes_in_the_original_chat_without_touching_another_project() -> Result<(), Box<dyn Error>> {
    let cx = creso_kit::TestAppContext::single();
    let project_a = Path::new("/nonexistent/creso-paste-a");
    let project_b = Path::new("/nonexistent/creso-paste-b");
    let image = pixel()?;
    cx.update(|app| -> Result<(), Box<dyn Error>> {
        AgentRegistry::init(&[], app);
        add_chat(project_a, 1, "shared", app);
        // The other project has a chat with the same ID and session number.
        add_chat(project_b, 1, "shared", app);

        let paste = AgentRegistry::begin_image_paste(project_a, 1, app).ok_or("no paste")?;
        assert!(chat(project_a, "shared", app).is_some_and(AgentSessionState::send_blocked));

        // The pasting window switches to project B; the chat lives on in another window
        // under a new session number after a reconnect.
        app.update_global::<AgentRegistry, _>(|reg, _| {
            if let Some(s) = reg
                .workspaces
                .get_mut(&normalize_workspace_path(project_a))
                .and_then(|rt| rt.session_mut(1))
            {
                s.local_id = 42;
            }
        });

        let outcome = AgentRegistry::finish_image_paste(&paste, Ok(image), app);
        assert!(matches!(outcome, ImagePasteOutcome::Attached));
        let original = chat(project_a, "shared", app).ok_or("chat gone")?;
        assert!(!original.send_blocked());
        assert_eq!(original.attachments.len(), 1);
        let other = chat(project_b, "shared", app).ok_or("chat gone")?;
        assert!(other.attachments.is_empty() && other.pending_image_pastes.is_empty());

        // A second result for the same paste changes nothing.
        let again = AgentRegistry::finish_image_paste(&paste, Ok(pixel()?), app);
        assert!(matches!(again, ImagePasteOutcome::Stale));
        assert_eq!(
            chat(project_a, "shared", app).map(|s| s.attachments.len()),
            Some(1)
        );
        Ok(())
    })
}

#[test]
fn overlapping_pastes_from_two_windows_finish_independently() -> Result<(), Box<dyn Error>> {
    let cx = creso_kit::TestAppContext::single();
    let project = Path::new("/nonexistent/creso-paste-shared");
    let image = pixel()?;
    cx.update(|app| -> Result<(), Box<dyn Error>> {
        AgentRegistry::init(&[], app);
        add_chat(project, 7, "shared", app);
        let first = AgentRegistry::begin_image_paste(project, 7, app).ok_or("no paste")?;
        let second = AgentRegistry::begin_image_paste(project, 7, app).ok_or("no paste")?;
        assert_ne!(first.id, second.id);

        let failed = AgentRegistry::finish_image_paste(
            &second,
            Err(AgentError::Protocol(String::from("bad image"))),
            app,
        );
        assert!(matches!(failed, ImagePasteOutcome::Failed(_)));
        let pending = chat(project, "shared", app).ok_or("chat gone")?;
        assert!(pending.send_blocked());
        assert!(pending.pending_image_pastes.contains(&first.id));

        let attached = AgentRegistry::finish_image_paste(&first, Ok(image), app);
        assert!(matches!(attached, ImagePasteOutcome::Attached));
        let done = chat(project, "shared", app).ok_or("chat gone")?;
        assert!(!done.send_blocked());
        let labels: Vec<&str> = done.attachments.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Screenshot 1"]);
        Ok(())
    })
}

#[test]
fn a_closed_chat_or_evicted_project_is_stale() -> Result<(), Box<dyn Error>> {
    let cx = creso_kit::TestAppContext::single();
    let project = Path::new("/nonexistent/creso-paste-gone");
    cx.update(|app| -> Result<(), Box<dyn Error>> {
        AgentRegistry::init(&[], app);
        add_chat(project, 3, "gone", app);
        assert!(AgentRegistry::begin_image_paste(project, 99, app).is_none());
        let paste = AgentRegistry::begin_image_paste(project, 3, app).ok_or("no paste")?;
        app.update_global::<AgentRegistry, _>(|reg, _| reg.workspaces.clear());
        let outcome = AgentRegistry::finish_image_paste(&paste, Ok(pixel()?), app);
        assert!(matches!(outcome, ImagePasteOutcome::Stale));
        Ok(())
    })
}
