use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use serde_json::{Value, json};

use super::{SavedProject, Tools};
use crate::test_desk::{Desk, Failure, PROJECT, asks, chat};
use crate::watch::Watch;

fn saved() -> Vec<SavedProject> {
    ["/home/dev/shop", "/home/dev/blog"]
        .into_iter()
        .map(|path| SavedProject {
            name: path.rsplit('/').next().unwrap_or_default().to_owned(),
            path: PathBuf::from(path),
        })
        .collect()
}

/// The tools and the chats the user was asked about.
fn tools(desk: &Desk) -> (Tools, Arc<Mutex<Vec<String>>>) {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&asked);
    let ask = move |request: creso_remote::LiveRequest| {
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request.chat_id);
    };
    let watch: Arc<Mutex<Watch>> = Arc::default();
    let tools = Tools::new(desk.bridge.clone(), watch, saved, Box::new(ask));
    (tools, asked)
}

fn ok(outcome: &ToolCallOutcome) -> Result<Value, Failure> {
    if outcome.is_error() {
        return Err(outcome.text().into());
    }
    Ok(serde_json::from_str(outcome.text())?)
}

fn at<'a>(value: &'a Value, path: &str) -> &'a Value {
    value.pointer(path).unwrap_or(&Value::Null)
}

#[test]
fn projects_and_chats_are_listed_and_read() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let (tools, _) = tools(&desk);
    let waiting = asks(
        chat(
            "a",
            "waiting_for_approval",
            &[("User", "Test it"), ("Assistant", "Sure")],
        )?,
        "cargo test",
    )?;
    desk.set_chats(vec![waiting])?;
    let projects = ok(&tools.call("live_list_projects", &json!({})))?;
    assert_eq!(at(&projects, "/projects/0/project_id"), PROJECT);
    assert_eq!(at(&projects, "/projects/0/chats_waiting_for_user"), 1);
    assert_eq!(at(&projects, "/only_saved/0/name"), "blog");
    assert_eq!(at(&projects, "/only_saved/1"), &Value::Null);

    let chats = ok(&tools.call("live_list_chats", &json!({ "project_id": PROJECT })))?;
    assert_eq!(at(&chats, "/chats/0/waits_for_user"), "permission");
    assert_eq!(at(&chats, "/agents").as_array().map(Vec::len), Some(2));

    let arguments = json!({ "project_id": PROJECT, "chat_id": "a" });
    let read = ok(&tools.call("live_read_chat", &arguments))?;
    assert_eq!(at(&read, "/waiting_request/detail"), "cargo test");
    assert_eq!(at(&read, "/last_messages/1/text"), "Sure");
    Ok(())
}

#[test]
fn work_is_handed_to_new_and_existing_chats() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let (tools, _) = tools(&desk);
    desk.set_chats(vec![chat("a", "idle", &[])?])?;
    let mut start = json!({ "project_id": PROJECT, "message": "Fix the cart" });
    let started = ok(&tools.call("live_start_chat", &start))?;
    assert_eq!(at(&started, "/chat_id"), "new-1");
    if let Some(start) = start.as_object_mut() {
        start.insert(String::from("agent"), json!("Cursor"));
    }
    let refused = tools.call("live_start_chat", &start);
    assert!(refused.is_error() && refused.text().contains("codex"));

    let message = json!({ "project_id": PROJECT, "chat_id": "a", "message": "Go on" });
    ok(&tools.call("live_send_message", &message))?;
    // Codex, because the newest chat uses it.
    assert_eq!(
        desk.commands(),
        ["create Codex: Fix the cart", "send a: Go on"]
    );
    Ok(())
}

#[test]
fn a_new_chat_uses_the_model_the_user_names() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let (tools, _) = tools(&desk);
    let agent = json!({ "project_id": PROJECT, "agent": "Codex" });
    let models = ok(&tools.call("live_list_models", &agent))?;
    assert_eq!(at(&models, "/models/1/name"), "GPT-5.6 Mini");
    assert_eq!(at(&models, "/used_without_a_choice"), "gpt-5.6");

    let start = |model: &str| {
        let start = json!({
            "project_id": PROJECT, "message": "Fix it", "agent": "codex", "model": model
        });
        tools.call("live_start_chat", &start)
    };
    let refused = start("Opus");
    assert!(refused.is_error() && refused.text().contains("GPT-5.6 Mini"));
    let started = ok(&start("mini"))?;
    assert_eq!(at(&started, "/model"), "GPT-5.6 Mini");
    // An unknown model starts nothing.
    assert_eq!(
        desk.commands(),
        [
            "models Codex",
            "models Codex",
            "models Codex",
            "create Codex with gpt-5.6-mini: Fix it"
        ]
    );
    Ok(())
}

#[test]
fn the_agent_can_only_have_the_user_asked() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let (tools, asked) = tools(&desk);
    let waiting = asks(chat("a", "waiting_for_approval", &[])?, "cargo test")?;
    desk.set_chats(vec![waiting, chat("b", "idle", &[])?])?;
    let arguments = |chat: &str| json!({ "project_id": PROJECT, "chat_id": chat });
    ok(&tools.call("live_ask_request", &arguments("a")))?;
    assert!(tools.call("live_ask_request", &arguments("b")).is_error());
    let asked = asked.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(asked, ["a"]);
    assert!(desk.commands().is_empty(), "nothing was answered");
    Ok(())
}

#[test]
fn a_refused_project_change_is_reported() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let (tools, _) = tools(&desk);
    for (tool, arguments) in [
        ("live_create_project", json!({ "name": "weather" })),
        (
            "live_make_project_available",
            json!({ "path": "/home/dev/blog" }),
        ),
    ] {
        let refused = tools.call(tool, &arguments);
        assert!(refused.is_error());
        assert_eq!(refused.text(), "Not allowed.");
    }
    assert!(tools.call("live_create_project", &json!({})).is_error());
    Ok(())
}
