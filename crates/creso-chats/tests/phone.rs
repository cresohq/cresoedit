//! A paired phone and the real chat manager, with and without an editor.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "tests may block on files and processes"
)]

#[expect(dead_code, reason = "`manager.rs` uses the rest")]
mod support;

use std::error::Error;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use creso_chats_client::protocol::{ChatSettings, Command, EditorChange, PhoneCommand, ToLogic};
use creso_core::{RemoteAccessConfig, RemoteBindMode};
use creso_remote::workspace_id_for_path;
use serde_json::{Value, json};
use support::*;

/// A phone that knows only the address and its key.
struct Paired {
    port: u16,
    token: String,
}

/// The answer to one request, or `None` when nobody answers.
fn http(port: u16, token: &str, method: &str, path: &str, body: &Value) -> Option<(u16, Value)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok()?;
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let request = format!(
        "{method} /api/v1/{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\
         Authorization: Bearer {token}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    let status = answer.split(' ').nth(1)?.parse().ok()?;
    let (_, body) = answer.split_once("\r\n\r\n")?;
    Some((status, serde_json::from_str(body).unwrap_or_default()))
}

/// The whole answer to a recording.
fn dictate(port: u16, token: &str, sound: &[u8]) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .ok()?;
    let head = format!(
        "POST /api/v1/dictation HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\
         Authorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n",
        sound.len()
    );
    stream.write_all(head.as_bytes()).ok()?;
    stream.write_all(sound).ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    Some(answer)
}

impl Paired {
    fn get(&self, path: &str) -> Option<(u16, Value)> {
        http(self.port, &self.token, "GET", path, &Value::Null)
    }

    /// Whether Live, Creso Pilot, and routines are there; `None` when nobody answers.
    fn has_editor(&self) -> Option<bool> {
        let (_, me) = self.get("me")?;
        me.get("chat_live")?.as_bool()
    }

    fn send(&self, user: &User, chat: &str, text: &str, id: &str) -> Option<u16> {
        let project = workspace_id_for_path(&user.project());
        let path = format!("workspaces/{project}/chats/{chat}/prompt");
        let body = json!({ "prompt": text, "request_id": id });
        http(self.port, &self.token, "POST", &path, &body).map(|(status, _)| status)
    }

    fn rename(&self, user: &User, chat: &str, title: &str) -> Option<u16> {
        let project = workspace_id_for_path(&user.project());
        let path = format!("workspaces/{project}/chats/{chat}/title");
        let body = json!({ "title": title });
        http(self.port, &self.token, "POST", &path, &body).map(|(status, _)| status)
    }
}

fn free_port() -> Result<u16, Box<dyn Error>> {
    Ok(TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
}

fn settings(editor: &Editor, port: u16, enabled: bool, stay_reachable: bool) {
    let settings = ChatSettings {
        auto_update_clis: false,
        remote: RemoteAccessConfig {
            enabled,
            stay_reachable,
            port,
            bind_mode: RemoteBindMode::Localhost,
            ..RemoteAccessConfig::default()
        },
        ..ChatSettings::default()
    };
    let change = EditorChange::Settings(settings);
    editor.line.say(ToLogic::Editor(vec![change]));
}

fn pair(editor: &mut Editor, port: u16) -> Result<Paired, Box<dyn Error>> {
    editor.until("the server", |editor| editor.phone.is_serving())?;
    let asked = editor.request(Command::Phone(PhoneCommand::StartPairing))?;
    editor.answer(asked)??;
    editor.until("a code", |editor| editor.phone.pairing.is_some())?;
    let code = editor.phone.pairing.as_ref().map(|pairing| &pairing.code);
    let body = json!({ "code": code, "device_label": "Phone" });
    let (_, answer) = http(port, "", "POST", "pair", &body).ok_or("no answer")?;
    let token = answer.get("token").and_then(Value::as_str);
    let token = token.ok_or("not paired")?.to_owned();
    editor.until("the device", |editor| {
        editor.phone.pairing.is_none() && editor.phone.devices.len() == 1
    })?;
    Ok(Paired { port, token })
}

fn count(user: &User, line: &str) -> usize {
    user.log().iter().filter(|logged| *logged == line).count()
}

#[test]
fn a_phone_goes_on_while_the_editor_is_closed_and_updated() -> TestResult {
    let user = User::new()?;
    let program = installed(&user)?;
    let port = free_port()?;
    let mut editor = Editor::that_is(&user, &program, &[])?;
    settings(&editor, port, true, true);
    editor.start_chat(&user)?;
    let chat = editor.chat().ok_or("no chat")?.chat_id.clone();
    let phone = pair(&mut editor, port)?;
    assert_eq!(phone.has_editor(), Some(true));
    assert_eq!(phone.rename(&user, &chat, "Cart rework"), Some(202));
    editor.until("the new title", |editor| {
        editor
            .chat()
            .is_some_and(|chat| chat.title == "Cart rework")
    })?;

    drop(editor);
    wait_until("the end of the editor", || {
        phone.has_editor() == Some(false)
    })?;
    let sent = || phone.send(&user, &chat, "from the phone", "id-1");
    assert_eq!(sent(), Some(202));
    wait_until("the message", || count(&user, "prompt from the phone") == 1)?;

    let old = user.manager().ok_or("no manager")?;
    update(&program)?;
    wait_until("the new version", || {
        user.manager().is_some_and(|manager| manager != old)
    })?;
    // It did not hear the answer, so it says it again.
    wait_until("the server", || sent() == Some(202))?;
    assert_eq!(phone.send(&user, &chat, "one more", "id-2"), Some(202));
    wait_until("the next message", || count(&user, "prompt one more") == 1)?;
    assert_eq!(count(&user, "prompt from the phone"), 1, "it was sent once");

    // Turned off, nothing holds the manager.
    let editor = Editor::that_is(&user, &program, &[])?;
    settings(&editor, port, true, false);
    wait_until("the editor", || phone.has_editor() == Some(true))?;
    drop(editor);
    wait_until("the end of the manager", || user.manager().is_none())?;
    assert_eq!(phone.get("health"), None);
    Ok(())
}

/// The sound is far longer than anything else that goes to an editor.
#[test]
fn a_recording_of_ten_minutes_reaches_the_editor_whole() -> TestResult {
    let user = User::new()?;
    let port = free_port()?;
    let mut editor = Editor::start(&user)?;
    settings(&editor, port, true, false);
    let token = pair(&mut editor, port)?.token;
    let mut sound = vec![0_u8; 10 * 60 * 32_000];
    sound.extend([1, 7]);
    let phone = std::thread::spawn(move || dictate(port, &token, &sound));
    editor.until("the recording", |_| phone.is_finished())?;
    let answer = phone.join().map_err(|_| "the phone failed")?;
    let answer = answer.ok_or("no answer")?;
    assert!(
        answer.ends_with(r#"{"text":"19200002 bytes, last Some(7)"}"#),
        "{answer}"
    );
    Ok(())
}

#[test]
fn a_device_that_is_removed_is_out_and_the_server_stops_when_turned_off() -> TestResult {
    let user = User::new()?;
    let port = free_port()?;
    let mut editor = Editor::start(&user)?;
    settings(&editor, port, true, false);
    let phone = pair(&mut editor, port)?;
    let device_id = editor.phone.devices.first().ok_or("no device")?.id.clone();
    let asked = editor.request(Command::Phone(PhoneCommand::Revoke { device_id }))?;
    editor.answer(asked)??;
    editor.until("no device", |editor| editor.phone.devices.is_empty())?;
    assert_eq!(phone.get("me").map(|(status, _)| status), Some(401));

    settings(&editor, port, false, false);
    editor.until("the end of the server", |editor| !editor.phone.is_serving())?;
    wait_until("the free port", || phone.get("health").is_none())
}
