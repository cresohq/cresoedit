//! The life of a place: a program plays the extension.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_agents::{AgentHub, AgentProfilesConfig};
use creso_chats::agent_registry::ChatFolders;
use creso_chats_client::protocol::StartChat;
use creso_extension_api::targets::Contribution;
use creso_extensions::session::SessionProgram;
use creso_kit::TestAppContext;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::coalesced_writer::CoalescedWriter;

use super::*;
use crate::here::AppChats as _;
use creso_chats::agent_registry::AgentRegistry;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// An extension that says it is ready and notes in `dir` when it closes a place.
fn offer(dir: &Path) -> Offer {
    let script = r#"#!/bin/sh
while IFS= read -r msg; do
  id=$(echo "$msg" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$msg" in
    *hello*) echo '{"type":"ready","api_version":1,"capabilities":["agent.targets"]}'; continue ;;
    *prepare*) value='{"location":"DIR","url":"DIR","branch":"out"}' ;;
    *status*) value='{"state":"ready","message":""}' ;;
    *teardown*) echo closed >> DIR/log; value=null ;;
    *shutdown*) exit 0 ;;
    *) continue ;;
  esac
  echo "{\"type\":\"result\",\"id\":$id,\"value\":$value}"
done
"#
    .replace("DIR", &dir.to_string_lossy());
    Offer {
        target: Contribution::new("test", "Test", "Test"),
        extension: "test".into(),
        program: SessionProgram::from_binary(script.into_bytes()),
        registry: Arc::default(),
        window: 1,
    }
}

/// Runs `cx` until `check` holds: the extension is a real process.
fn wait_for(cx: &TestAppContext, what: &str, check: impl Fn(&App) -> bool) -> TestResult {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if cx.update(|cx| check(cx)) {
            return Ok(());
        }
        if Instant::now() > end {
            return Err(format!("never: {what}").into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn live(project: &Path, chat_id: &str, cx: &App) -> Option<bool> {
    let chat = chats::chat_by_id(project, chat_id, cx)?;
    Some(chat.target.as_ref()?.location().is_ok())
}

/// Starts a chat in a place and returns its id once the agent was started there.
fn start(project: &Path, dir: &Path, cx: &TestAppContext) -> TestResult<String> {
    let (path, offer) = (project.to_path_buf(), offer(dir));
    let task = cx.update(|cx| prepare(path, ProviderId::Codex, offer, cx));
    let target = cx.foreground_executor().block_test(task)?;
    assert_eq!(target.info.location()?, dir.canonicalize()?);
    let chat_id = target.chat_id.clone();
    cx.update(|cx| {
        let mut chat = StartChat::new(ProviderId::Codex);
        chat.target = Some(target);
        chats::start(project.to_path_buf(), chat, "Chat".into(), cx, |_, _| {});
    });
    wait_for(cx, "the chat runs in its place", |cx| {
        live(project, &chat_id, cx) == Some(true)
    })?;
    Ok(chat_id)
}

#[test]
fn a_place_lives_as_long_as_its_chat() -> TestResult {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("place");
    std::fs::create_dir(&dir)?;
    let _ = creso_extensions::extract_executables_into(&dir);
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cx = TestAppContext::single();
    cx.executor().allow_parking();
    let (hub, _agents) = AgentHub::scripted();
    cx.update(|cx| {
        let mut profiles = AgentProfilesConfig::default();
        let binary = std::env::current_exe()?;
        profiles.custom_binaries.insert(ProviderId::Codex, binary);
        let (writer, _never_saved) = CoalescedWriter::new(drop::<AgentProfilesConfig>);
        cx.set_global(SharedAgentProfiles::new(profiles, writer));
        crate::link::connect_here(cx);
        let folders = ChatFolders::inside(temp.path());
        AgentRegistry::init_with(hub, folders, &[], &mut cx.chats());
        let command = Command::OpenProject {
            project: project.clone(),
            viewer: 1,
        };
        chats::tell(command, cx);
        TestResult::Ok(())
    })?;
    let closed = |count: usize| {
        let log = dir.join("log");
        move |_: &App| {
            std::fs::read_to_string(&log).is_ok_and(|log| log == "closed\n".repeat(count))
        }
    };

    let first = start(&project, &dir, &cx)?;
    for (phase, ready) in [(Phase::Lost, false), (Phase::Ready, true)] {
        let status = Status::new(phase, String::new());
        cx.update(|cx| report(&project, &first, status, cx));
        wait_for(&cx, "the state shows", |cx| {
            live(&project, &first, cx) == Some(ready)
        })?;
    }
    cx.update(|cx| {
        let command = Command::Archive {
            project: project.clone(),
            chats: vec![first.clone()],
            unused_only: false,
        };
        chats::tell(command, cx);
    });
    wait_for(&cx, "archiving closes the place", closed(1))?;

    start(&project, &dir, &cx)?;
    assert_eq!(cx.update(close_all).len(), 1);
    wait_for(&cx, "quitting closes the place", closed(2))?;
    Ok(())
}
