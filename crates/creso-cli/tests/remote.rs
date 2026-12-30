//! Real processes: `cresocli remote`, the chat manager it leaves behind, and a phone that knows
//! only what the terminal showed.

#![cfg(unix)]

mod support;

use std::error::Error;
use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};
use support::*;

/// What stands in the settings file besides the two switches.
fn settings_file(port: u16) -> String {
    format!(
        "# mine\ntheme_id = \"creso-paper\" # bright\nauto_check_updates = false\n\n[remote]\n\
         port = {port} # free here\nbind_mode = \"localhost\"\nfrom_the_future = 1\n"
    )
}

fn user_with_port() -> Result<(User, u16), Box<dyn Error>> {
    let user = User::new()?;
    let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
    fs::write(user.settings("config.toml"), settings_file(port))?;
    Ok((user, port))
}

/// A phone that knows only the address and its key.
struct Phone {
    port: u16,
    token: String,
}

impl Phone {
    /// Pairs with the code `terminal` shows.
    fn pair(port: u16, terminal: &Terminal, name: &str) -> Result<Self, Box<dyn Error>> {
        terminal.shows("Waiting for a phone")?;
        let output = terminal.output();
        let code = output.lines().rev().find_map(|line| {
            let line = line.trim().strip_prefix("Code ")?;
            Some(line.trim().to_owned())
        });
        let code = code.ok_or("no code")?;
        let stranger = Self {
            port,
            token: String::new(),
        };
        let ask = json!({ "code": code, "device_label": name });
        let (status, answer) = stranger.http("POST", "pair", &ask).ok_or("no answer")?;
        let token = answer.get("token").and_then(Value::as_str);
        let token = token.ok_or_else(|| format!("{status}: {answer}"))?;
        let (again, _) = stranger.http("POST", "pair", &ask).ok_or("no answer")?;
        assert_ne!(again, 200, "a code works once");
        Ok(Self {
            port,
            token: token.to_owned(),
        })
    }

    /// The answer to one request, or `None` when nobody answers.
    fn http(&self, method: &str, path: &str, body: &Value) -> Option<(u16, Value)> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).ok()?;
        let limit = Some(Duration::from_secs(10));
        stream.set_read_timeout(limit).ok()?;
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let request = format!(
            "{method} /api/v1/{path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\
             Authorization: Bearer {}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            self.port,
            self.token,
            body.len()
        );
        stream.write_all(request.as_bytes()).ok()?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer).ok()?;
        let status = answer.split(' ').nth(1)?.parse().ok()?;
        let (_, body) = answer.split_once("\r\n\r\n")?;
        Some((status, serde_json::from_str(body).unwrap_or_default()))
    }

    fn get(&self, path: &str) -> Option<(u16, Value)> {
        self.http("GET", path, &Value::Null)
    }

    fn is_let_in(&self) -> bool {
        self.get("me").is_some_and(|(status, _)| status == 200)
    }

    /// One of the projects the phone lists.
    fn project(&self, name: &str) -> Option<Value> {
        let (_, listed) = self.get("workspaces")?;
        let mut projects = list(&listed, "workspaces").into_iter();
        projects.find(|project| text(project, "name") == name)
    }

    fn chats(&self, project: &str) -> Vec<Value> {
        let id = self.project(project).map(|project| text(&project, "id"));
        let path = format!("workspaces/{}/chats", id.unwrap_or_default());
        self.get(&path)
            .map_or_default(|(_, listed)| list(&listed, "active"))
    }

    /// A chat with its messages.
    fn chat(&self, project: &str, chat: &str) -> Value {
        let id = self.project(project).map(|project| text(&project, "id"));
        let path = format!("workspaces/{}/chats/{chat}", id.unwrap_or_default());
        self.get(&path).map_or(Value::Null, |(_, chat)| chat)
    }

    fn post(&self, project: &str, path: &str, body: &Value) -> TestResult {
        let project = self.project(project).ok_or("the phone lacks the project")?;
        let path = format!("workspaces/{}/{path}", text(&project, "id"));
        let (status, answer) = self.http("POST", &path, body).ok_or("no answer")?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(format!("{path}: {status} {answer}").into())
        }
    }
}

fn text(value: &Value, field: &str) -> String {
    let text = value.get(field).and_then(Value::as_str);
    text.unwrap_or_default().to_owned()
}

fn list(value: &Value, field: &str) -> Vec<Value> {
    let list = value.get(field).and_then(Value::as_array);
    list.cloned().unwrap_or_default()
}

fn is_free(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_err()
}

/// Turns the Companion on and pairs a phone.
fn paired(user: &User, port: u16, name: &str) -> Result<Phone, Box<dyn Error>> {
    let mut terminal = Terminal::open(user, "project", &["remote"])?;
    let phone = Phone::pair(port, &terminal, name)?;
    terminal.shows(&format!("Paired with “{name}”"))?;
    assert!(terminal.ends()?, "{}", terminal.output());
    terminal.shows("until you run `cresocli remote off`")?;
    Ok(phone)
}

#[test]
fn a_phone_works_with_the_chats_of_the_terminal_until_it_is_turned_off() -> TestResult {
    let (user, port) = user_with_port()?;
    let mut chat = Terminal::open(&user, "project", &[])?;
    chat.types("hello")?;
    chat.shows("Answer to hello")?;
    assert!(is_free(port), "a chat opens no port");

    let phone = paired(&user, port, "Pixel")?;
    let config = fs::read_to_string(user.settings("config.toml"))?;
    let on = settings_file(port) + "enabled = true\nstay_reachable = true\n";
    assert_eq!(config, on);

    // The chat of the terminal, with a question the phone answers.
    wait_until(|| phone.project("project").is_some())?;
    let chats = phone.chats("project");
    let [only] = &*chats else {
        return Err(format!("{chats:?}").into());
    };
    let id = text(only, "chat_id");
    let path = format!("chats/{id}/prompt");
    phone.post("project", &path, &json!({ "prompt": "ask me" }))?;
    chat.shows("[permission required] Run it")?;
    let request = || {
        let chat = phone.chat("project", &id);
        let asked = chat.pointer("/pending_permission/request_id");
        asked.and_then(Value::as_str).map(str::to_owned)
    };
    wait_until(|| request().is_some())
        .map_err(|_| format!("no question in {}", phone.chat("project", &id)))?;
    assert_eq!(user.count("answer yes"), 0, "nothing is allowed by itself");
    let answer = json!({ "request_id": request(), "option_id": "yes" });
    phone.post("project", &format!("chats/{id}/permission"), &answer)?;
    chat.shows("Thank you")?;
    assert_eq!(user.count("answer yes"), 1);

    // No terminal is left, and the phone starts a chat.
    chat.types("/quit")?;
    assert!(chat.ends()?);
    let new = json!({ "provider": "cursor", "initial_prompt": "from the phone" });
    phone.post("project", "chats", &new)?;
    wait_until(|| user.count("prompt from the phone") == 1)?;

    let (is_ok, output) = user.pipe(&["remote", "status"], "")?;
    assert!(is_ok && output.contains("Remote Companion: on"), "{output}");
    assert!(output.contains("Pixel  (ID "), "{output}");

    let (is_ok, output) = user.pipe(&["remote", "off"], "")?;
    assert!(is_ok, "{output}");
    assert!(is_free(port));
    let config = fs::read_to_string(user.settings("config.toml"))?;
    assert_eq!(config, on.replace("= true", "= false"));
    wait_until(|| user.manager().is_none())
}

#[test]
fn a_device_is_removed_also_while_the_companion_is_off() -> TestResult {
    let (user, port) = user_with_port()?;
    let old = paired(&user, port, "Old phone")?;
    let new = paired(&user, port, "New phone")?;
    let (is_ok, output) = user.pipe(&["remote", "revoke", "old PHONE"], "")?;
    assert!(is_ok, "{output}");
    assert!(!old.is_let_in() && new.is_let_in());

    let (is_ok, output) = user.pipe(&["remote", "revoke", "Nokia"], "")?;
    assert!(!is_ok && output.contains("no paired device"), "{output}");

    assert!(user.pipe(&["remote", "off"], "")?.0);
    wait_until(|| user.manager().is_none())?;
    let (is_ok, output) = user.pipe(&["remote", "revoke", "New phone"], "")?;
    assert!(is_ok, "{output}");
    let (_, output) = user.pipe(&["remote", "status"], "")?;
    assert!(output.contains("Remote Companion: off"), "{output}");
    assert!(output.contains("Paired devices: none"), "{output}");
    Ok(())
}

#[test]
fn the_phone_stays_connected_after_an_update_and_a_crash() -> TestResult {
    let (user, port) = user_with_port()?;
    let phone = paired(&user, port, "Pixel")?;
    let old = user.manager().ok_or("no manager")?;
    replace(&user.program())?;
    wait_until(|| user.manager().is_some_and(|manager| manager != old))?;
    wait_until(|| phone.is_let_in() && phone.project("project").is_some())?;

    kill(user.manager().ok_or("no manager")?)?;
    wait_until(|| !phone.is_let_in())?;
    // Any program that needs the manager brings the Companion back.
    let mut chat = Terminal::open(&user, "project/part", &[])?;
    wait_until(|| phone.is_let_in() && phone.project("project").is_some())?;
    chat.types("/quit")?;
    assert!(chat.ends()?);
    assert!(phone.is_let_in(), "it goes on without the terminal");

    // One that ended in order, like at a restart of the computer, does not.
    let manager = user.manager().ok_or("no manager")?;
    let ended = std::process::Command::new("kill")
        .arg(manager.to_string())
        .status()?;
    assert!(ended.success());
    wait_until(|| user.manager().is_none())?;
    let (is_ok, output) = user.pipe(&[], "one\n")?;
    assert!(is_ok && output.contains("Answer to one"), "{output}");
    assert!(is_free(port));
    Ok(())
}

#[test]
fn a_port_in_use_is_named() -> TestResult {
    let (user, port) = user_with_port()?;
    let taken = TcpListener::bind(("127.0.0.1", port))?;
    let (is_ok, output) = user.pipe(&["remote"], "")?;
    assert!(!is_ok, "{output}");
    assert!(output.contains(&format!("uses port {port}")), "{output}");
    // The manager itself would try again only minutes later.
    drop(taken);
    paired(&user, port, "Pixel")?;
    Ok(())
}
