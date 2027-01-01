//! Two computers with real chat managers, a phone, and a tablet that connect with few codes.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "tests may block on files and processes"
)]

#[expect(dead_code, reason = "`manager.rs` uses the rest")]
mod support;

use std::collections::BTreeMap;
use std::error::Error;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use creso_chats_client::computers::{ComputerStore, SavedComputer, connect};
use creso_chats_client::protocol::{ChatSettings, Command, EditorChange, PhoneCommand, ToLogic};
use creso_core::{RemoteAccessConfig, RemoteBindMode};
use serde_json::{Value, json};
use support::*;

const PHONE: &str = "phone-0000-0000-0001";
const TABLET: &str = "tablet-000-0000-0002";

/// A computer with an open editor.
struct Desk {
    editor: Editor,
    user: User,
    port: u16,
}

/// What one computer gave a phone or a tablet.
struct Access {
    port: u16,
    token: String,
    host_id: String,
}

fn send(port: u16, token: &str, path: &str, body: &Value) -> Result<(u16, Value), Box<dyn Error>> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(LIMIT))
        .http_status_as_error(false);
    let agent: ureq::Agent = config.build().into();
    let url = format!("http://127.0.0.1:{port}/api/v1/{path}");
    let token = format!("Bearer {token}");
    let mut answer = if body.is_null() {
        agent.get(&url).header("Authorization", token).call()?
    } else {
        let request = agent.post(&url).header("Authorization", token);
        request.send_json(body)?
    };
    Ok((answer.status().as_u16(), answer.body_mut().read_json()?))
}

fn text(value: &Value, key: &str) -> Result<String, Box<dyn Error>> {
    let text = value.get(key).and_then(Value::as_str);
    Ok(text
        .ok_or_else(|| format!("no {key} in {value}"))?
        .to_owned())
}

fn redeem(port: u16, code: &str, client: &str) -> Result<Access, Box<dyn Error>> {
    let body =
        json!({"code": code, "device_label": "Same name", "client_id": client, "kind": "phone"});
    let (status, answer) = send(port, "", "pair", &body)?;
    assert_eq!(status, 200, "{answer}");
    Ok(Access {
        port,
        token: text(&answer, "token")?,
        host_id: text(&answer, "host_id")?,
    })
}

impl Access {
    fn post(&self, path: &str, body: &Value) -> Result<(u16, Value), Box<dyn Error>> {
        send(self.port, &self.token, path, body)
    }

    fn me(&self) -> Result<(u16, Value), Box<dyn Error>> {
        self.post("me", &Value::Null)
    }

    /// Introduces the computer of `other` to this one.
    fn introduce(&self, other: &Self) -> Result<(u16, Value), Box<dyn Error>> {
        let wanted = json!({"client_id": self.host_id});
        let (status, ticket) = other.post("connect/tickets", &wanted)?;
        if status != 200 {
            return Ok((status, ticket));
        }
        let offer = json!({
            "host_id": other.host_id,
            "name": "Same name",
            "addresses": [format!("http://127.0.0.1:{}", other.port)],
            "ticket": text(&ticket, "ticket")?,
        });
        self.post("connect/offers", &offer)
    }

    /// Uses the computer `host_id` as well, which this one knows.
    fn join(&self, host_id: &str, client: &str) -> Result<Self, Box<dyn Error>> {
        let (status, answer) = self.post("connect/join", &json!({"host_id": host_id}))?;
        assert_eq!(status, 200, "{answer}");
        let address = answer.pointer("/addresses/0").and_then(Value::as_str);
        let port = address.and_then(|address| address.rsplit(':').next());
        redeem(
            port.ok_or("no port")?.parse()?,
            &text(&answer, "ticket")?,
            client,
        )
    }
}

impl Desk {
    fn new() -> Result<Self, Box<dyn Error>> {
        let user = User::new()?;
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let editor = Editor::start(&user)?;
        let mut desk = Self { editor, user, port };
        desk.set(true, true)?;
        Ok(desk)
    }

    fn set(&mut self, enabled: bool, connect_devices: bool) -> TestResult {
        let settings = ChatSettings {
            auto_update_clis: false,
            remote: RemoteAccessConfig {
                enabled,
                connect_devices,
                port: self.port,
                bind_mode: RemoteBindMode::Localhost,
                ..RemoteAccessConfig::default()
            },
            ..ChatSettings::default()
        };
        let change = EditorChange::Settings(settings);
        self.editor.line.say(ToLogic::Editor(vec![change]));
        self.editor
            .until("the server", |editor| editor.phone.is_serving() == enabled)
    }

    fn pair(&mut self, client: &str) -> Result<Access, Box<dyn Error>> {
        self.command(PhoneCommand::StartPairing)?;
        self.editor
            .until("a code", |editor| editor.phone.pairing.is_some())?;
        let pairing = self.editor.phone.pairing.as_ref();
        let code = pairing.ok_or("no code")?.code.clone();
        redeem(self.port, &code, client)
    }

    fn command(&mut self, command: PhoneCommand) -> TestResult {
        let asked = self.editor.request(Command::Phone(command))?;
        self.editor.answer(asked)??;
        Ok(())
    }

    fn store(&self) -> Result<ComputerStore, Box<dyn Error>> {
        let found = files(self.user.0.path())?;
        let credentials = found
            .iter()
            .find(|path| path.ends_with("computer-credentials"))
            .and_then(|path| path.parent());
        let list = found.iter().find(|path| path.ends_with("computers.json"));
        let list = list.ok_or("no list of computers")?;
        Ok(ComputerStore::new(
            list.clone(),
            credentials.ok_or("no tokens")?,
        ))
    }

    fn computers(&self) -> Result<Vec<SavedComputer>, Box<dyn Error>> {
        Ok(self.store()?.load()?.computers)
    }

    /// Opens the computers of the list, as an editor does.
    fn open(&self) -> Result<Vec<creso_chats_client::computers::ComputerLine>, Box<dyn Error>> {
        let store = self.store()?;
        let mut lines = Vec::new();
        for computer in store.load()?.computers {
            let token = store.token(&computer.id)?.ok_or("no token")?;
            lines.push(connect(&computer.id, computer.address, token)?.0);
        }
        Ok(lines)
    }

    fn devices(&mut self, count: usize) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
        self.editor
            .until("the devices", |editor| editor.phone.devices.len() == count)?;
        let devices = self.editor.phone.devices.iter();
        Ok(devices
            .map(|device| (device.via.clone().unwrap_or_default(), device.id.clone()))
            .collect())
    }
}

fn files(folder: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            found.extend(files(&entry.path())?);
        }
        found.push(entry.path());
    }
    Ok(found)
}

#[test]
fn three_codes_connect_two_computers_a_phone_and_a_tablet() -> TestResult {
    let (mut a, mut b) = (Desk::new()?, Desk::new()?);
    let (at_a, at_b) = (a.pair(PHONE)?, b.pair(PHONE)?);
    assert_ne!(
        at_a.host_id, at_b.host_id,
        "the same name, but two computers"
    );
    for (to, other) in [(&at_a, &at_b), (&at_b, &at_a), (&at_a, &at_b)] {
        assert_eq!(to.introduce(other)?, (200, json!({"connected": true})));
    }
    a.editor
        .until("the computer", |editor| editor.phone.computers > 0)?;
    assert_eq!((a.computers()?.len(), b.computers()?.len()), (1, 1));
    // Both connect without the phone.
    let (_a_sees_b, _b_sees_a) = (a.open()?, b.open()?);
    for desk in [&mut a, &mut b] {
        desk.editor.until("the other computer", |editor| {
            editor.phone.has_phones() && editor.phone.devices.len() == 2
        })?;
    }

    let tablet = a.pair(TABLET)?;
    wait_until("the other computer in the answer", || {
        tablet.me().is_ok_and(|(_, me)| {
            me.pointer("/connect/computers/0/host_id") == Some(&json!(at_b.host_id))
        })
    })?;
    let tablet_at_b = tablet.join(&at_b.host_id, TABLET)?;
    assert_eq!(tablet_at_b.me()?.0, 200);
    assert_eq!(tablet_at_b.introduce(&at_a)?.0, 403, "it introduces nobody");

    // B removes the tablet: its access at A stays, and A cannot bring it back.
    let id = b
        .devices(3)?
        .into_iter()
        .find(|(via, _)| via.contains("CresoEdit"));
    let (_, device_id) = id.ok_or("the tablet is not listed")?;
    b.command(PhoneCommand::Revoke { device_id })?;
    assert_eq!(tablet_at_b.me()?.0, 401);
    assert_eq!(tablet.me()?.0, 200);
    let (status, _) = tablet.post("connect/join", &json!({"host_id": at_b.host_id}))?;
    assert_eq!(status, 409);

    // Turned off, nothing new is connected, and everything else stays.
    b.set(true, false)?;
    wait_until("the setting", || {
        at_a.introduce(&at_b).is_ok_and(|(status, _)| status == 403)
    })?;
    assert_eq!(at_b.me()?.0, 200);
    Ok(())
}

#[test]
fn a_computer_that_is_off_is_connected_when_it_comes_back() -> TestResult {
    let (mut a, mut b) = (Desk::new()?, Desk::new()?);
    let (at_a, at_b) = (a.pair(PHONE)?, b.pair(PHONE)?);
    assert_eq!(at_b.introduce(&at_a)?, (200, json!({"connected": true})));

    // A gets what B made for it only after B is off.
    let wanted = json!({"client_id": at_a.host_id});
    let (_, ticket) = at_b.post("connect/tickets", &wanted)?;
    b.set(false, true)?;
    let offer = json!({
        "host_id": at_b.host_id,
        "name": "Same name",
        "addresses": [format!("http://127.0.0.1:{}", b.port)],
        "ticket": text(&ticket, "ticket")?,
    });
    let answer = at_a.post("connect/offers", &offer)?;
    assert_eq!(answer, (200, json!({"connected": false})));

    // Both start again, and the phone does nothing more.
    a.set(false, true)?;
    a.set(true, true)?;
    b.set(true, true)?;
    assert_eq!(a.editor.phone.computers, 0);
    let _b_sees_a = b.open()?;
    a.editor
        .until("the computer", |editor| editor.phone.computers > 0)?;
    assert_eq!(a.computers()?.len(), 1);
    b.devices(2)?;
    Ok(())
}

/// The user removes a computer in one place, and it is gone in every list of both.
#[test]
fn a_removed_computer_leaves_every_list_of_both_computers() -> TestResult {
    for from_list in [false, true] {
        let (mut a, mut b) = (Desk::new()?, Desk::new()?);
        let (at_a, at_b) = (a.pair(PHONE)?, b.pair(PHONE)?);
        for (to, other) in [(&at_a, &at_b), (&at_b, &at_a)] {
            assert_eq!(to.introduce(other)?, (200, json!({"connected": true})));
        }
        // Each one uses what the other gave it.
        let lines = (a.open()?, b.open()?);
        a.devices(2)?;
        b.devices(2)?;
        for desk in [&mut a, &mut b] {
            desk.editor.until("the other computer", |editor| {
                let devices = editor.phone.devices.iter();
                devices.filter(|device| device.via.is_some()).count() == 1
                    && editor.phone.has_phones()
            })?;
        }
        let (a_changes, b_changes) = (a.editor.phone.computers, b.editor.phone.computers);
        if from_list {
            a.command(PhoneCommand::RemoveComputer {
                host_id: at_b.host_id.clone(),
                blocks: true,
            })?;
        } else {
            let devices = a.devices(2)?.into_iter();
            let mut others = devices.filter(|(via, _)| !via.is_empty());
            let (_, device_id) = others.next().ok_or("the computer is not listed")?;
            a.command(PhoneCommand::Revoke { device_id })?;
        }
        a.devices(1)?;
        b.devices(1)?;
        a.editor
            .until("the list of A", |editor| editor.phone.computers > a_changes)?;
        b.editor
            .until("the list of B", |editor| editor.phone.computers > b_changes)?;
        assert_eq!((a.computers()?, b.computers()?), (Vec::new(), Vec::new()));
        drop(lines);

        // The phones stay, and what they said before the removal counts for nothing.
        assert_eq!((at_a.me()?.0, at_b.me()?.0), (200, 200));
        assert_eq!(at_a.introduce(&at_b)?.0, 403);
        assert_eq!(at_b.introduce(&at_a)?.0, 403);
    }
    Ok(())
}
