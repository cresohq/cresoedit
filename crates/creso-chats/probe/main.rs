//! The chat manager and an agent for the tests with real processes (`tests/manager.rs`).
//!
//! As the manager it says what `PROBE_*` tells it. As the agent (`acp`) it notes every prompt and
//! every answer to its questions in `PROBE_LOG`, so that a test can count them.

use std::collections::HashMap;
use std::error::Error;
use std::fs::OpenOptions;
use std::io::{self, BufRead as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use creso_chats::manager::Parts;
use creso_manager::{Greeting, Place, manager_requested};
use serde_json::{Value, json};

fn main() -> ExitCode {
    let done = if manager_requested() {
        manager()
    } else if std::env::args().any(|argument| argument == "acp") {
        agent()
    } else {
        // The question for the version, the account, or the models.
        writeln!(io::stdout(), "1.0.0").map_err(Into::into)
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn manager() -> Result<(), Box<dyn Error>> {
    let place = PathBuf::from(std::env::var_os("PROBE_PLACE").ok_or("no PROBE_PLACE")?);
    let mut greeting = Greeting::own(&[]);
    if let Ok(protocol) = std::env::var("PROBE_PROTOCOL") {
        greeting.protocol = protocol.parse()?;
    }
    let parts = Parts {
        release: || (),
        icons: |_| None,
        asks: |_| None,
    };
    creso_chats::manager::run_as(Place::in_folder(&place), greeting, parts)?;
    Ok(())
}

#[expect(clippy::disallowed_methods, reason = "a program without an interface")]
fn note(line: &str) -> Result<(), Box<dyn Error>> {
    let path = std::env::var_os("PROBE_LOG").ok_or("no PROBE_LOG")?;
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(format!("{line}\n").as_bytes())?;
    Ok(())
}

fn send(message: Value) -> Result<(), Box<dyn Error>> {
    let mut message = message;
    if let Some(fields) = message.as_object_mut() {
        fields.insert(String::from("jsonrpc"), json!("2.0"));
    }
    let mut output = io::stdout().lock();
    writeln!(output, "{message}")?;
    output.flush()?;
    Ok(())
}

fn at<'a>(value: &'a Value, path: &str) -> &'a Value {
    value.pointer(path).unwrap_or(&Value::Null)
}

fn say(session: &Value, text: &str) -> Result<(), Box<dyn Error>> {
    send(
        json!({ "method": "session/update", "params": { "sessionId": session, "update": {
        "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text }}}}),
    )
}

#[expect(clippy::disallowed_methods, reason = "a program without an interface")]
fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(1500));
}

/// Changes a file of the project, and says so before and after.
#[expect(clippy::disallowed_methods, reason = "a program without an interface")]
fn edit(session: &Value, file: &str) -> Result<(), Box<dyn Error>> {
    let path = std::env::current_dir()?.join(file);
    let announce = |update: &str, status: &str| {
        send(
            json!({ "method": "session/update", "params": { "sessionId": session, "update": {
            "sessionUpdate": update, "toolCallId": file, "title": "Edit", "kind": "edit",
            "status": status, "locations": [{ "path": path }] }}}),
        )
    };
    announce("tool_call", "in_progress")?;
    std::thread::sleep(std::time::Duration::from_millis(50));
    std::fs::write(&path, "agent\n")?;
    announce("tool_call_update", "completed")
}

/// Answers every prompt at once, or after a moment when it has `slow` in it. One with `edit`
/// changes two files first, with a moment in between. A prompt with `ask`
/// waits for a permission first, and one with `wait` is never answered.
fn agent() -> Result<(), Box<dyn Error>> {
    note(&format!("agent {}", std::process::id()))?;
    #[cfg(unix)]
    note(&format!(
        "started by {}",
        std::os::unix::process::parent_id()
    ))?;
    if let Ok(key) = std::env::var("PROBE_KEY") {
        note(&format!("key {key}"))?;
    }
    let mut asked = HashMap::new();
    let mut number = 1000;
    for line in io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let id = at(&request, "/id").clone();
        let session = at(&request, "/params/sessionId").clone();
        let end = |id: &Value| send(json!({ "id": id, "result": { "stopReason": "end_turn" } }));
        match at(&request, "/method").as_str() {
            Some("session/prompt") => {
                let parts = at(&request, "/params/prompt").as_array();
                let text: String = parts
                    .into_iter()
                    .flatten()
                    .filter_map(|part| at(part, "/text").as_str())
                    .collect();
                let text = text.lines().last().unwrap_or_default().to_owned();
                note(&format!("prompt {text}"))?;
                if text.contains("edit") {
                    edit(&session, "a.txt")?;
                    pause();
                    edit(&session, "b.txt")?;
                }
                if text.contains("slow") {
                    pause();
                }
                if text.contains("ask") {
                    number += 1;
                    asked.insert(number, (id, session.clone()));
                    send(
                        json!({ "id": number, "method": "session/request_permission",
                        "params": { "sessionId": session,
                            "toolCall": { "toolCallId": "t", "title": "Run it", "kind": "execute" },
                            "options": [
                                { "optionId": "yes", "name": "Allow", "kind": "allow_once" },
                                { "optionId": "no", "name": "Reject", "kind": "reject_once" }]}}),
                    )?;
                } else if !text.contains("wait") {
                    say(&session, &format!("Answer to {text}"))?;
                    end(&id)?;
                }
            }
            Some("session/new") => {
                send(json!({ "id": id, "result": { "sessionId": "probe" } }))?;
            }
            Some("initialize") => send(
                json!({ "id": id, "result": { "protocolVersion": 1, "agentCapabilities": {} } }),
            )?,
            Some(_) if !id.is_null() => send(json!({ "id": id, "result": {} }))?,
            Some(_) => {}
            None => {
                let answered = id.as_u64().and_then(|id| asked.remove(&id));
                if let Some((prompt, session)) = answered {
                    note(&format!(
                        "answer {}",
                        at(&request, "/result/outcome/optionId")
                    ))?;
                    say(&session, "Thank you")?;
                    end(&prompt)?;
                }
            }
        }
    }
    Ok(())
}
