use std::error::Error;
use std::path::Path;

use creso_agents::ProviderId;

use super::*;
use crate::agent_registry::normalize_workspace_path;
use crate::context::ReadCx;
use crate::testing::TestHost;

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

fn add_chat(cwd: &Path, local_id: LocalSessionId, chat_id: &str, cx: &mut Cx<'_>) {
    let canonical = normalize_workspace_path(cwd);
    cx.update_global::<AgentRegistry, _>(|reg, _| {
        reg.ensure_workspace_mut(&canonical, true)
            .sessions
            .push(session(local_id, chat_id, cwd));
    });
}

fn chat<'a>(cwd: &Path, chat_id: &str, cx: &'a ReadCx<'_>) -> Option<&'a AgentSessionState> {
    cx.global::<AgentRegistry>()
        .workspace(cwd)?
        .session_by_chat_id(chat_id)
}

#[test]
fn an_image_reaches_only_the_chat_it_was_pasted_into_and_only_once() -> Result<(), Box<dyn Error>> {
    let cx = TestHost::new();
    let project_a = Path::new("/nonexistent/creso-paste-a");
    let project_b = Path::new("/nonexistent/creso-paste-b");
    let image = pixel()?;
    cx.update(|app| -> Result<(), Box<dyn Error>> {
        AgentRegistry::init(&[], app);
        add_chat(project_a, 1, "shared", app);
        // The other project has a chat with the same ID and session number.
        add_chat(project_b, 1, "shared", app);

        AgentRegistry::begin_paste(project_a, 1, 5, app);
        assert!(chat(project_a, "shared", app).is_some_and(AgentSessionState::send_blocked));
        assert!(AgentRegistry::finish_paste(
            project_a,
            1,
            5,
            Some(image.clone()),
            app
        ));
        // A second result for the same paste changes nothing.
        assert!(!AgentRegistry::finish_paste(
            project_a,
            1,
            5,
            Some(image),
            app
        ));

        let original = chat(project_a, "shared", app).ok_or("chat gone")?;
        assert!(!original.send_blocked());
        assert_eq!(original.attachments.len(), 1);
        let other = chat(project_b, "shared", app).ok_or("chat gone")?;
        assert!(other.attachments.is_empty() && other.pending_image_pastes.is_empty());
        Ok(())
    })
}

#[test]
fn overlapping_pastes_finish_independently() -> Result<(), Box<dyn Error>> {
    let cx = TestHost::new();
    let project = Path::new("/nonexistent/creso-paste-shared");
    let image = pixel()?;
    cx.update(|app| -> Result<(), Box<dyn Error>> {
        AgentRegistry::init(&[], app);
        add_chat(project, 7, "shared", app);
        AgentRegistry::begin_paste(project, 7, 1, app);
        AgentRegistry::begin_paste(project, 7, 2, app);

        // The second image cannot be read: the chat still waits for the first one.
        assert!(!AgentRegistry::finish_paste(project, 7, 2, None, app));
        let pending = chat(project, "shared", app).ok_or("chat gone")?;
        assert!(pending.send_blocked());

        assert!(AgentRegistry::finish_paste(project, 7, 1, Some(image), app));
        let done = chat(project, "shared", app).ok_or("chat gone")?;
        assert!(!done.send_blocked());
        let labels: Vec<&str> = done.attachments.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Screenshot 1"]);
        Ok(())
    })
}

#[test]
fn an_image_for_a_closed_chat_is_dropped() -> Result<(), Box<dyn Error>> {
    let cx = TestHost::new();
    let project = Path::new("/nonexistent/creso-paste-gone");
    let image = pixel()?;
    cx.update(|app| {
        AgentRegistry::init(&[], app);
        add_chat(project, 3, "gone", app);
        AgentRegistry::begin_paste(project, 3, 1, app);
        app.update_global::<AgentRegistry, _>(|reg, _| reg.workspaces.clear());
        assert!(!AgentRegistry::finish_paste(
            project,
            3,
            1,
            Some(image),
            app
        ));
    });
    Ok(())
}
