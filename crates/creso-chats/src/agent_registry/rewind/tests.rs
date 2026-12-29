//! A rewind ends in the project it started in, also after its window closed or switched projects.

use std::error::Error;
use std::path::{Path, PathBuf};

use creso_agents::{AgentRunState, ChatMessageRole, LocalSessionId, ProviderId};

use creso_chats_client::protocol::RewoundPrompt;

use super::AgentRegistry;
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::normalize_workspace_path;
use crate::context::ReadCx;
use crate::testing::TestHost;

/// The same id in both projects proves the lookup goes by project, not by id alone.
const CHAT: LocalSessionId = 7;

/// A chat with three user messages (ids 1, 2, 3) whose rewind is still running.
fn rewinding_chat(cwd: &Path) -> AgentSessionState {
    let mut chat = AgentSessionState::new(
        CHAT,
        "chat".into(),
        cwd.into(),
        ProviderId::Codex,
        None,
        None,
        String::new(),
    );
    for text in ["first", "second", "third"] {
        chat.push_message(ChatMessageRole::User, text.into(), Vec::new(), false);
    }
    chat.run_state = AgentRunState::Idle;
    chat.rewinding = true;
    chat.last_error = Some(crate::words::ChatError::Message("old".into()));
    chat
}

/// Two projects with one rewinding chat each and no window attached: the window that started
/// the rewind closed or switched to another project.
fn detached_projects(
    cx: &TestHost,
) -> Result<(tempfile::TempDir, PathBuf, PathBuf), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    std::fs::create_dir_all(temp.path().join("first"))?;
    std::fs::create_dir_all(temp.path().join("second"))?;
    let first = normalize_workspace_path(&temp.path().join("first"));
    let second = normalize_workspace_path(&temp.path().join("second"));
    cx.update(|app| {
        AgentRegistry::init(&[], app);
        app.update_global::<AgentRegistry, _>(|reg, _| {
            for cwd in [&first, &second] {
                reg.ensure_workspace_mut(cwd, false)
                    .sessions
                    .push(rewinding_chat(cwd));
            }
        });
    });
    Ok((temp, first, second))
}

fn chat(cwd: &Path, app: &ReadCx<'_>) -> Option<(bool, Vec<String>, Option<String>)> {
    let chat = app
        .global::<AgentRegistry>()
        .workspace(cwd)?
        .session(CHAT)?;
    let texts = chat.messages.iter().map(|msg| msg.text.clone()).collect();
    Some((
        chat.send_blocked(),
        texts,
        chat.last_error.as_ref().map(ToString::to_string),
    ))
}

fn texts(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

#[test]
fn cancelled_or_failed_rewind_unlocks_the_chat_after_its_window_left() -> Result<(), Box<dyn Error>>
{
    let cx = TestHost::new();
    let (_temp, first, second) = detached_projects(&cx)?;
    cx.update(|app| {
        assert_eq!(
            AgentRegistry::finish_rewind(&first, CHAT, None, app),
            Some(3)
        );
        let all = texts(&["first", "second", "third"]);
        assert_eq!(
            chat(&first, app),
            Some((false, all.clone(), Some("old".into())))
        );
        assert_eq!(chat(&second, app), Some((true, all, Some("old".into()))));
    });
    Ok(())
}

#[test]
fn successful_rewind_trims_only_the_chat_in_its_own_project() -> Result<(), Box<dyn Error>> {
    let cx = TestHost::new();
    let (_temp, first, second) = detached_projects(&cx)?;
    cx.update(|app| {
        assert_eq!(
            AgentRegistry::finish_rewind(&first, CHAT, Some(2), app),
            Some(1)
        );
        assert_eq!(chat(&first, app), Some((false, texts(&["first"]), None)));
        let all = texts(&["first", "second", "third"]);
        assert_eq!(chat(&second, app), Some((true, all, Some("old".into()))));
    });
    Ok(())
}

#[test]
fn finished_rewind_lets_a_project_without_windows_unload() -> Result<(), Box<dyn Error>> {
    let cx = TestHost::new();
    let (_temp, first, _second) = detached_projects(&cx)?;
    cx.update(|app| {
        AgentRegistry::evict_if_unused(&first, app);
        assert!(app.global::<AgentRegistry>().workspace(&first).is_some());
        AgentRegistry::finish_rewind(&first, CHAT, None, app);
        AgentRegistry::evict_if_unused(&first, app);
        assert!(app.global::<AgentRegistry>().workspace(&first).is_none());
        assert_eq!(AgentRegistry::finish_rewind(&first, CHAT, None, app), None);
    });
    Ok(())
}

#[test]
fn unsent_replacement_prompt_stays_in_the_chat() -> Result<(), Box<dyn Error>> {
    let cx = TestHost::new();
    let (_temp, first, second) = detached_projects(&cx)?;
    cx.update(|app| {
        AgentRegistry::finish_rewind(&first, CHAT, Some(2), app);
        let prompt = RewoundPrompt {
            text: "again".into(),
            attachments: Vec::new(),
            send: false,
            keep: true,
        };
        let sent = AgentRegistry::go_on_after_rewind(&first, CHAT, prompt, app);
        assert!(!sent);
        let kept = texts(&["first", "Unsent replacement prompt\n\nagain"]);
        assert_eq!(chat(&first, app), Some((false, kept, None)));
        assert_eq!(chat(&second, app).map(|(_, texts, _)| texts.len()), Some(3));
    });
    Ok(())
}
